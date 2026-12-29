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
    helium: '#fff59a',
    titanium: '#b6cfed',
    carbon: '#c98f4e',
    hydrogen: '#ff8793',
    argon: '#efa8fa',
    sonnet: '#ffc9a8',
    haiku: '#a3ffe0',
    codex: '#7fdc62',
    claude: '#f0956c',
    gemini: '#6f9dff',
  };

  const LINEAGE_COLORS_LIGHT = {
    neon: '#0f766e',
    opus: '#9a4c00',
    mythos: '#7e22ce',
    grok: '#3f6212',
    savant: '#b91c1c',
    leona: '#a3145a',
    qwen: '#0369a1',
    astra: '#5b21b6',
    group: '#1e293b',
    user: '#0f766e',
    raw_index: '#334155',
    helium: '#715b00',
    titanium: '#334155',
    carbon: '#634018',
    hydrogen: '#9c1c30',
    argon: '#7e22ce',
    sonnet: '#80402f',
    haiku: '#115e59',
    codex: '#166534',
    claude: '#9a3f14',
    gemini: '#1d4ed8',
  };

  // ---- GENERATED LINEAGE COLOURS ----
  // Any other lineage hashes (FNV-1a) onto a golden-angle hue plus a saturation/lightness tier.
  // Equal HSL lightness is not equal contrast (blue is dark, yellow is bright), so the lightness
  // range starts wherever the hue clears WCAG AA on the least favourable surface it can sit on.
  const AA_CONTRAST = 4.5;
  const WORST_SURFACE = { dark: '#242e42', light: '#d8d3c5' }; // --surface-hover in style.css

  function fnv1a(str) {
    let h = 0x811c9dc5;
    for (let i = 0; i < str.length; i++) h = Math.imul(h ^ str.charCodeAt(i), 0x01000193) >>> 0;
    return h;
  }

  // Hex rather than hsl(): canvas, SVG and `${color}66` alpha suffixes all consume this string.
  function hslToHex(h, s, l) {
    const a = (s / 100) * Math.min(l / 100, 1 - l / 100);
    const channel = (n) => {
      const k = (n + h / 30) % 12;
      const v = l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
      return Math.round(v * 255).toString(16).padStart(2, '0');
    };
    return `#${channel(0)}${channel(8)}${channel(4)}`;
  }

  function luminance(hex) {
    const [r, g, b] = [1, 3, 5].map((i) => {
      const c = parseInt(hex.slice(i, i + 2), 16) / 255;
      return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  }

  function contrast(hexA, hexB) {
    const a = luminance(hexA), b = luminance(hexB);
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  }

  function generatedColor(agent, theme) {
    const h = fnv1a(agent);
    const light = theme === 'light';
    const hue = ((h & 0xfff) * 137.50776) % 360;
    const satPart = ((h >>> 12) & 0x3ff) / 0x3ff;
    const lumPart = ((h >>> 22) & 0x3ff) / 0x3ff;
    const sat = light ? 68 + satPart * 18 : 74 + satPart * 16;
    const step = light ? -0.5 : 0.5;
    let edge = light ? 40 : 62; // the end of the range nearest the background
    while (contrast(hslToHex(hue, sat, edge), WORST_SURFACE[theme]) < AA_CONTRAST && edge > 4 && edge < 96) edge += step;
    // Spread away from the background, so hues that hit the same limit still differ in tone
    return hslToHex(hue, sat, edge + Math.sign(step) * lumPart * 10);
  }

  // Canvas and SVG cannot use var(), so resolve the CSS tokens once per theme.
  const tokenCache = {};
  function token(name) {
    const key = `${state.theme}:${name}`;
    if (!tokenCache[key]) {
      tokenCache[key] = getComputedStyle(document.documentElement).getPropertyValue(`--${name}`).trim();
    }
    return tokenCache[key];
  }

  function themePalette() {
    const light = state.theme === 'light';
    return {
      light,
      bloom: !light,
      caused: token('cyan'),
      linked: token('amber'),
      nodeTitle: token('text'),
      nodeDate: token('text-muted'),
      packet: token('white'),
      ...(light ? {
        nodeBg: '#ffffff',
        nodeCenterBg: '#f0ece3',
        nodeStroke: '#8d8679',
        ring1: 'rgba(0, 109, 143, 0.28)',
        ring2: 'rgba(17, 21, 29, 0.16)',
        ring3: 'rgba(143, 25, 168, 0.20)',
      } : {
        nodeBg: '#131924',
        nodeCenterBg: '#1a2335',
        nodeStroke: '#3c4c68',
        ring1: 'rgba(24, 236, 255, 0.20)',
        ring2: 'rgba(180, 210, 255, 0.11)',
        ring3: 'rgba(234, 94, 255, 0.14)',
      }),
    };
  }

  const VIEW_META = {
    chronicle: { title: 'CHRONICLE', sub: 'LIVING MEMORY ARCHIVE' },
    graph:     { title: 'CAUSAL GRAPH', sub: 'LINKS AND EVIDENCE CHAINS ACROSS MEMORIES' },
    memory:    { title: 'MEMORY CORE', sub: 'ALWAYS-HOT CORE SECTIONS AND BI-TEMPORAL FACTS' },
    dreaming:  { title: 'DREAMING', sub: 'SLEEP CONSOLIDATION AND RESEARCH RIGOR' },
    ops:       { title: 'OPS & MCP', sub: 'CRYPTOGRAPHIC CHAIN SEALS, DAEMON STATUS, AND HARNESS SETUP' },
    settings:  { title: 'SETTINGS', sub: 'EPISTEMIC NERVE CENTER' },
  };

  const state = {
    view: 'chronicle',
    feedMode: 'episodes',
    overview: null,
    episodes: [],
    dreams: [],
    chapters: [],
    rawTurns: [],
    feedHasMore: { episodes: false, dreams: false, chapters: false, raw: false },
    feedLoadingMore: false,
    factsHasMore: false,
    factsLoadingMore: false,
    selectedEpisode: null,
    selectedDream: null,
    selectedChapter: null,
    selectedRaw: null,
    selectedAuthor: null,
    sleepState: null,
    rawViewMode: 'formatted',
    rawContentCache: new Map(),
    autoStartDaemonTried: false,
    userStoppedDaemon: false,
    lastDaemonOnline: null,
    selectedEpistemicStatus: 'all',
    pinnedItem: null,
    lineagesExpanded: false,
    scopeFilter: '',
    pinnedFact: null,
    hubs: [],
    hubsLimit: 40,
    hubsHasMore: false,
    graphSearchQuery: '',
    graphSearchResults: null,
    graphSearchLoading: false,
    graphHistory: [],
    graph: null,
    graphAllMode: true,
    graph3dMode: false,
    graphMaxHops: 2,
    graphTransform: { x: 0, y: 0, scale: 1 },
    _labelEase: new Map(),
    _nodeAnim: new Map(),
    orbit: { yaw: 0.42, pitch: 0.48, zoom: 0.96, panX: 0, panY: 0, dragging: false, panning: false, hoverId: null, selectedId: null, pointerX: 0, pointerY: 0, pointerInside: false },
    projected3d: [],
    projectedLabels3d: [],
    nodeDetailCache: new Map(),
    coreHistoryCache: new Map(),
    coreHistoryOpen: new Map(),
    evidenceOverlay: false,
    evidenceOverlayTouched: false,
    agentPickerOpen: false,
    coreSections: [],
    selectedScope: null,
    facts: [],
    ops: null,
    rigorSnap: null,
    agentIdentities: {},
    selectedHarnessSlug: null,
    wizardAgent: null,
    wizardBudget: 8192,
    includeRetiredFacts: false,
    factScopeFilter: 'all',
    factFilterQuery: '',
    factDiffMode: false,
    factExpandAll: false,
    factCollapsedOverrides: new Map(),
    factExpandedId: null,
    factRevIdx: new Map(),
    factHistoryCache: new Map(),
    configOriginal: null,
    configDraft: null,
    embedderCatalog: null,
    embedderLoading: false,
    embedderDownloading: null,
    embedderDownloadProgress: null,
    embedderUninstalling: null,
    embedderConfirm: null, // { kind: 'download'|'uninstall', preset: string }
    configSaving: false,
    pendingElevatedConfirm: false,
    verifyResult: null,
    verifyingChain: false,
    backingUp: false,
    syncingMarkdown: false,
    daemonBusy: false,
    sleepBusy: false,
    sleepConsole: null,
    opsConsole: null,
    buildInfo: { title: 'KIROKU', detail: '', channel: 'release', debug_tools: false },
    indexProgress: null,
    localIndexing: null,
    reembedModal: null, // { changes: [[label, before, after]], rechunk: bool, phase: 'confirm'|'running'|'done'|'error', startedAt: number, result: null, error: null }
    previewIndexing: false,
    updateInfo: null,
    tailscale: null,
    tailscaleLoading: false,
    hmacModal: null,
    updateInstalling: false,
    updateInstallResult: null,
    updateShowNotes: false,
    postUpdateState: null,
    postUpdateBusy: false,
    postUpdateResult: null,
    setup: {
      step: 'choose',
      status: null,
      busy: null,
      discover: null,
      discovering: false,
      backfillResult: null,
      backfillMode: 'multi-lineage',
      backfillTarget: '',
      backfillEmbed: false,
      confirmSingleAgent: false,
      expandedPrompt: null,
      remapModel: null,
      showAllModels: false,
      initDraft: null,
      editHarnessSlug: null,
      customHarnessOpen: false,
      customHarness: {
        preset: 'generic',
        configPath: '',
        containerKey: 'mcpServers',
        agentId: '',
        budget: 16384,
        transcriptDir: '',
      },
    },
    lineageCreatorOpen: false,
    lineageFilter: '',
    embedderAdvOpen: false,
    settingsSection: 'general',
    theme: 'dark',
    themePref: 'system', // 'system' | 'dark' | 'light'
    osAppTheme: 'dark',
    osTrayTheme: 'dark',
    trayStyle: 'monochrome', // 'monochrome' | 'colored'
    trayMode: 'system', // 'system' | 'dark' | 'light'
    platform: 'macos',
    autostart: null,
    autostartBusy: { app: false, daemon: false },
    previewBadge: null, // dev-only preview: null | 'update' | 'alert'
    lastBadgeKey: '',
    time: 0,
    t0: performance.now(),
  };

  const $ = (id) => document.getElementById(id);
  const generatedColors = new Map();
  const colorFor = (agent) => {
    const map = state.theme === 'light' ? LINEAGE_COLORS_LIGHT : LINEAGE_COLORS_DARK;
    const id = (agent || 'raw_index').trim().toLowerCase();
    if (Object.hasOwn(map, id)) return map[id];
    const key = `${state.theme}:${id}`;
    if (!generatedColors.has(key)) generatedColors.set(key, generatedColor(id, state.theme));
    return generatedColors.get(key);
  };

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = String(text);
    return node;
  }

  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)');

  // Give a non-button row real button semantics (Tab, Enter, Space).
  function actionable(node, fn, label) {
    node.tabIndex = 0;
    node.setAttribute('role', 'button');
    if (label) node.setAttribute('aria-label', label);
    node.addEventListener('click', fn);
    node.addEventListener('keydown', (e) => {
      if (e.target === node && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); fn(e); }
    });
    return node;
  }

  // Break long paths and IDs after their separators instead of mid-word.
  function appendBreakable(host, str) {
    String(str).split(/([/_-])/).forEach((p) => {
      if (!p) return;
      host.appendChild(document.createTextNode(p));
      if (p === '/' || p === '_' || p === '-') host.appendChild(document.createElement('wbr'));
    });
    return host;
  }

  // ---- LOCAL TIMESTAMPS (SYSTEM TIMEZONE) ----
  const STAMP_FORMAT = new Intl.DateTimeFormat('en-US', {
    year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit',
    hourCycle: 'h23', timeZoneName: 'short',
  });

  // `mode`: 'full' = date, time and zone; 'minute' = date and time; 'date' = local calendar date.
  function fmtStamp(iso, mode = 'full') {
    const raw = String(iso || '').trim();
    if (!raw) return '—';
    if (/^\d{4}-\d\d-\d\d$/.test(raw)) return raw; // already a calendar date; parsing it would shift a day
    let at;
    if (/^\d{9,13}$/.test(raw)) {
      const n = Number(raw);
      at = new Date(raw.length <= 10 ? n * 1000 : n);
    } else {
      const zoned = /(?:Z|[+-]\d\d:?\d\d)$/i.test(raw);
      at = new Date(zoned ? raw.replace(' ', 'T') : `${raw.replace(' ', 'T')}Z`); // the store writes UTC
    }
    if (Number.isNaN(at.getTime())) return raw;
    const p = {};
    STAMP_FORMAT.formatToParts(at).forEach(({ type, value }) => { p[type] = value; });
    const date = `${p.year}-${p.month}-${p.day}`;
    if (mode === 'date') return date;
    return `${date} ${p.hour}:${p.minute}${mode === 'full' ? ` ${p.timeZoneName}` : ''}`;
  }

  function fnv1a36(str) {
    let h = 2166136261;
    const s = String(str || '');
    for (let i = 0; i < s.length; i += 1) {
      h ^= s.charCodeAt(i);
      h = Math.imul(h, 16777619);
    }
    return (h >>> 0).toString(36);
  }

  let avatarRev = 0;
  function avatarSigFor(agentId) {
    const k = String(agentId || '').toLowerCase();
    const ident = state.agentIdentities[k];
    if (!ident) return `0:${avatarRev}`;
    const src = ident.avatar_data_uri ? fnv1a36(ident.avatar_data_uri.slice(0, 128) + ident.avatar_data_uri.length) : '';
    return `${avatarRev}:${ident.harness || ''}:${ident.avatar_source || ''}:${src}`;
  }

  // The stored UTC string stays one hover away.
  function stampEl(iso, mode = 'full', cls = 'mono-dim') {
    const node = el('span', `${cls} stamp`.trim(), fmtStamp(iso, mode));
    if (iso) node.title = fmtStamp(iso, 'full') || String(iso);
    return node;
  }

  // ---- OFFICIAL PROVIDER / HARNESS MONOCHROME SVG MARKS (24x24) ----
  const HARNESS_SVG_PATHS = {
    // Official Google Antigravity mark
    agy: '<path d="M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"/>',
    // Official Google Gemini 4-point star
    gemini: '<path d="M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z"/>',
    // Official Anthropic Claude sunburst
    claude: '<path d="M4.709 15.955l4.72-2.647.08-.23-.08-.128H9.2l-.79-.048-2.698-.073-2.339-.097-2.266-.122-.571-.121L0 11.784l.055-.352.48-.321.686.06 1.52.103 2.278.158 1.652.097 2.449.255h.389l.055-.157-.134-.098-.103-.097-2.358-1.596-2.552-1.688-1.336-.972-.724-.491-.364-.462-.158-1.008.656-.722.881.06.225.061.893.686 1.908 1.476 2.491 1.833.365.304.145-.103.019-.073-.164-.274-1.355-2.446-1.446-2.49-.644-1.032-.17-.619a2.97 2.97 0 01-.104-.729L6.283.134 6.696 0l.996.134.42.364.62 1.414 1.002 2.229 1.555 3.03.456.898.243.832.091.255h.158V9.01l.128-1.706.237-2.095.23-2.695.08-.76.376-.91.747-.492.584.28.48.685-.067.444-.286 1.851-.559 2.903-.364 1.942h.212l.243-.242.985-1.306 1.652-2.064.73-.82.85-.904.547-.431h1.033l.76 1.129-.34 1.166-1.064 1.347-.881 1.142-1.264 1.7-.79 1.36.073.11.188-.02 2.856-.606 1.543-.28 1.841-.315.833.388.091.395-.328.807-1.969.486-2.309.462-3.439.813-.042.03.049.061 1.549.146.662.036h1.622l3.02.225.79.522.474.638-.079.485-1.215.62-1.64-.389-3.829-.91-1.312-.329h-.182v.11l1.093 1.068 2.006 1.81 2.509 2.33.127.578-.322.455-.34-.049-2.205-1.657-.851-.747-1.926-1.62h-.128v.17l.444.649 2.345 3.521.122 1.08-.17.353-.608.213-.668-.122-1.374-1.925-1.415-2.167-1.143-1.943-.14.08-.674 7.254-.316.37-.729.28-.607-.461-.322-.747.322-1.476.389-1.924.315-1.53.286-1.9.17-.632-.012-.042-.14.018-1.434 1.967-2.18 2.945-1.726 1.845-.414.164-.717-.37.067-.662.401-.589 2.388-3.036 1.44-1.882.93-1.086-.006-.158h-.055L4.132 18.56l-1.13.146-.487-.456.061-.746.231-.243 1.908-1.312-.006.006z"/>',
    // Official OpenAI / Codex blossom knot
    codex: '<path d="M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z"/>',
    // Official OpenCode frame mark
    opencode: '<path d="M16 6H8v12h8V6zm4 16H4V2h16v20z"/>',
    // Official Qwen interlocking hexagon mark
    qwen: '<path d="M19.713 2.825h-5.907c0-.251-.066-.503-.196-.728L12.819.728A1.46 1.46 0 0 0 11.559 0h-1.58c-.52 0-1 .275-1.26.728l-2.42 4.19a1.45 1.45 0 0 0 0 1.453l.791 1.37c.26.448.74.727 1.26.727h11.36c.52 0 1-.275 1.26-.728l.79-1.37a1.45 1.45 0 0 0 0-1.451l-.79-1.37a1.46 1.46 0 0 0-1.26-.728zM.195 9.905l2.951 5.115a1.46 1.46 0 0 0-.531.531l-.791 1.37a1.45 1.45 0 0 0 0 1.452l.79 1.37c.26.448.74.727 1.26.727h4.84c.52 0 1-.275 1.26-.728l.79-1.37a1.45 1.45 0 0 0 0-1.451L5.086 7.083a1.46 1.46 0 0 0-1.26-.728h-1.58c-.52 0-1 .276-1.26.728l-.79 1.37a1.45 1.45 0 0 0 0 1.452m15.888 13.367 2.951-5.115c.217.125.469.196.728.196h1.582c.52 0 1-.275 1.26-.728l.79-1.37a1.45 1.45 0 0 0 0-1.451l-2.42-4.191a1.46 1.46 0 0 0-1.259-.728h-1.582c-.52 0-1 .276-1.259.728l-5.678 9.838a1.45 1.45 0 0 0 0 1.452l.79 1.37c.26.448.74.727 1.26.727h1.582c.52 0 1-.275 1.26-.728z"/>',
    // Official xAI Grok slash-ring mark
    grok: '<path d="M9.27 15.29l7.978-5.897c.391-.29.95-.177 1.137.272.98 2.369.542 5.215-1.41 7.169-1.951 1.954-4.667 2.382-7.149 1.406l-2.711 1.257c3.889 2.661 8.611 2.003 11.562-.953 2.341-2.344 3.066-5.539 2.388-8.42l.006.007c-.983-4.232.242-5.924 2.75-9.383.06-.082.12-.164.179-.248l-3.301 3.305v-.01L9.267 15.292M7.623 16.723c-2.792-2.67-2.31-6.801.071-9.184 1.761-1.763 4.647-2.483 7.166-1.425l2.705-1.25a7.808 7.808 0 00-1.829-1A8.975 8.975 0 005.984 5.83c-2.533 2.536-3.33 6.436-1.962 9.764 1.022 2.487-.653 4.246-2.34 6.022-.599.63-1.199 1.259-1.682 1.925l7.62-6.815"/>',
    // Official Cursor isometric cube-pointer mark
    cursor: '<path d="M22.106 5.68L12.5.135a.998.998 0 00-.998 0L1.893 5.68a.84.84 0 00-.419.726v11.186c0 .3.16.577.42.727l9.607 5.547a.999.999 0 00.998 0l9.608-5.547a.84.84 0 00.42-.727V6.407a.84.84 0 00-.42-.726zm-.603 1.176L12.228 22.92c-.063.108-.228.064-.228-.061V12.34a.59.59 0 00-.295-.51l-9.11-5.26c-.107-.062-.063-.228.062-.228h18.55c.264 0 .428.286.296.514z"/>',
    // Hermes winged caduceus crest (used when no Hermes profile photo exists + corner badge)
    hermes: '<line x1="12" y1="3" x2="12" y2="21" stroke="currentColor" stroke-width="1.9" fill="none"/><polyline points="3 7 8 10 12 7 16 10 21 7" fill="none" stroke="currentColor" stroke-width="1.9"/><polyline points="5 12 9 14 12 12 15 14 19 12" fill="none" stroke="currentColor" stroke-width="1.7"/>',
    // Pi / Oh My Pi glyph
    omp: '<line x1="4" y1="6" x2="20" y2="6" stroke="currentColor" stroke-width="2.2" fill="none"/><line x1="8.5" y1="6" x2="8.5" y2="19" stroke="currentColor" stroke-width="2.1" fill="none"/><path d="M15.5 6 V16.5 L18.5 18.5" fill="none" stroke="currentColor" stroke-width="2.1"/>',
    // T3 Code orchestrator triad (3 linked orchestration lanes)
    t3: '<path d="M4 5.5 H20 M12 5.5 V19" fill="none" stroke="currentColor" stroke-width="2.1"/><rect x="3.5" y="15" width="4.2" height="4.2" fill="currentColor"/><rect x="16.3" y="15" width="4.2" height="4.2" fill="currentColor"/><path d="M5.6 15 V11.5 H18.4 V15" fill="none" stroke="currentColor" stroke-width="1.6"/>',
    // Herdr multi-pane terminal orchestrator grid
    herdr: '<rect x="3.5" y="4" width="7.5" height="7" fill="none" stroke="currentColor" stroke-width="1.8"/><rect x="13" y="4" width="7.5" height="7" fill="none" stroke="currentColor" stroke-width="1.8"/><rect x="3.5" y="13" width="17" height="7" fill="none" stroke="currentColor" stroke-width="1.8"/><line x1="6" y1="16.5" x2="11" y2="16.5" stroke="currentColor" stroke-width="1.8"/>',
    // User operator mark
    user: '<rect x="8.5" y="4" width="7" height="7" fill="none" stroke="currentColor" stroke-width="1.9"/><path d="M4.5 20 L6.5 14.5 L17.5 14.5 L19.5 20" fill="none" stroke="currentColor" stroke-width="1.9"/>',
    // Group shared triad
    group: '<polygon points="12 4 20 18 4 18" fill="none" stroke="currentColor" stroke-width="1.7"/><rect x="10.2" y="2.5" width="3.6" height="3.6" fill="currentColor"/><rect x="2.5" y="16" width="3.6" height="3.6" fill="currentColor"/><rect x="17.9" y="16" width="3.6" height="3.6" fill="currentColor"/>',
    // Raw index stack
    raw_index: '<rect x="4" y="4" width="16" height="4" fill="none" stroke="currentColor" stroke-width="1.7"/><rect x="4" y="10" width="16" height="4" fill="none" stroke="currentColor" stroke-width="1.7"/><rect x="4" y="16" width="16" height="4" fill="none" stroke="currentColor" stroke-width="1.7"/>',
  };

  function normalizeHarnessSlug(h) {
    const s = (h || '').toLowerCase();
    if (s === 'antigravity' || s === 'agy') return 'agy';
    if (s === 't3' || s === 't3-code' || s === 't3_statev2') return 't3';
    if (s === 'herdr' || s === 'hc') return 'herdr';
    if (s === 'gemini') return 'gemini';
    if (s === 'claude' || s === 'claude-code') return 'claude';
    if (s === 'codex' || s === 'openai') return 'codex';
    if (s === 'opencode') return 'opencode';
    if (s === 'qwen') return 'qwen';
    if (s === 'grok' || s === 'xai') return 'grok';
    if (s === 'hermes') return 'hermes';
    if (s === 'cursor') return 'cursor';
    if (s === 'omp' || s === 'pi') return 'omp';
    if (s === 'user' || s === 'group' || s === 'raw_index') return s;
    return '';
  }

  function makeHarnessSvg(harnessSlug, cls = 'agent-avatar-svg') {
    const key = normalizeHarnessSlug(harnessSlug);
    const body = HARNESS_SVG_PATHS[key];
    if (!body) return null;
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('fill', 'currentColor');
    svg.setAttribute('fill-rule', 'evenodd');
    svg.setAttribute('class', cls);
    svg.setAttribute('aria-hidden', 'true');
    svg.innerHTML = body;
    return svg;
  }

  function agentIdentityFor(agentId) {
    const k = (agentId || '').toLowerCase();
    return state.agentIdentities[k] || null;
  }

  function displayNameFor(agentId) {
    const raw = String(agentId || '').trim();
    if (!raw) return '';
    const k = raw.toLowerCase();
    const ident = agentIdentityFor(k);
    if (ident && ident.display_name) return ident.display_name;
    const lineages = (state.overview && Array.isArray(state.overview.lineages)) ? state.overview.lineages : [];
    const ov = lineages.find((l) => String(l.agent_id || '').toLowerCase() === k);
    if (ov && ov.display_name) return ov.display_name;
    return raw;
  }

  function makeAgentAvatar(agentId, opts = {}) {
    const size = opts.size || 24;
    const showCornerHarness = !!opts.cornerBadge;
    const k = (agentId || '').toLowerCase();
    const ident = agentIdentityFor(k);
    const col = opts.color || colorFor(k);
    const harness = normalizeHarnessSlug(opts.harness || (ident && ident.harness) || '');

    const box = el('span', 'agent-avatar');
    box.style.width = `${size}px`;
    box.style.height = `${size}px`;
    box.style.setProperty('--av-color', col);

    const tipParts = [ident && ident.display_name ? `${ident.display_name} (${k})` : k.toUpperCase()];
    if (harness) tipParts.push(harness);
    box.title = tipParts.join(' · ');

    const drawGlyph = () => {
      const svg = makeHarnessSvg(k === 'qwen' ? 'qwen' : harness || k);
      if (svg) { box.appendChild(svg); return; }
      const mono = el('span', 'agent-avatar-mono', (k || '?').slice(0, 2));
      mono.style.fontSize = `${Math.max(8, Math.round(size * 0.42))}px`;
      box.appendChild(mono);
    };

    if (ident && ident.avatar_data_uri) {
      box.classList.add('has-photo');
      const img = document.createElement('img');
      img.className = 'agent-avatar-img';
      img.src = ident.avatar_data_uri;
      img.alt = k;
      img.decoding = 'async';
      img.addEventListener('error', () => {
        ident.avatar_data_uri = null;
        box.classList.remove('has-photo');
        clear(box);
        drawGlyph();
      });
      box.appendChild(img);
      if (showCornerHarness && harness && size >= 28) {
        const cornerSvg = makeHarnessSvg(harness, '');
        if (cornerSvg) {
          const corner = el('span', 'agent-avatar-corner');
          corner.appendChild(cornerSvg);
          box.appendChild(corner);
        }
      }
      return box;
    }

    drawGlyph();
    return box;
  }

  function makeHarnessBadge(harnessSlug, size = 20) {
    const h = normalizeHarnessSlug(harnessSlug);
    const colMap = {
      agy: colorFor('neon'),
      claude: colorFor('opus'),
      codex: colorFor('astra'),
      opencode: colorFor('savant'),
      grok: colorFor('grok'),
      hermes: colorFor('leona'),
      cursor: token('sky'),
      omp: token('amber'),
    };
    const box = el('span', 'agent-avatar');
    box.style.width = `${size}px`;
    box.style.height = `${size}px`;
    box.style.setProperty('--av-color', colMap[h] || 'var(--cyan)');
    const svg = makeHarnessSvg(h);
    if (svg) box.appendChild(svg);
    else box.appendChild(el('span', 'agent-avatar-mono', (h || '?').slice(0, 2)));
    return box;
  }

  function clear(node) { while (node.firstChild) node.removeChild(node.firstChild); }
  function fmtNum(n) { return Number(n || 0).toLocaleString('en-US'); }

  // Mechanical vertical digit ticker: rolls ONLY changed digit slots vertically, never flickers unchanged values.
  const tickerTimers = new WeakMap();
  function animateCounter(elNode, target) {
    if (!elNode) return;
    const end = Number(target || 0);
    const nextStr = fmtNum(end);
    const prevRaw = elNode.dataset.numVal;
    elNode.dataset.numVal = String(end);

    // Unchanged value -> strict no-op (zero DOM churn, zero flicker!)
    if (prevRaw !== undefined && Number(prevRaw) === end) return;

    const prevTimer = tickerTimers.get(elNode);
    if (prevTimer) { clearTimeout(prevTimer); tickerTimers.delete(elNode); }

    // Initial mount or reduced motion -> clean static render without fake count-up
    if (prevRaw === undefined || reduceMotion.matches) {
      elNode.textContent = nextStr;
      return;
    }

    const prevNum = Number(prevRaw);
    const prevStr = fmtNum(prevNum);
    const dir = end > prevNum ? 'up' : 'down';
    const maxLen = Math.max(prevStr.length, nextStr.length);
    const pPad = prevStr.padStart(maxLen, ' ');
    const nPad = nextStr.padStart(maxLen, ' ');

    clear(elNode);
    const frag = document.createDocumentFragment();
    for (let i = 0; i < maxLen; i++) {
      const a = pPad[i];
      const b = nPad[i];
      if (b === ' ') {
        // Reserve fixed slot width while shrinking across a digit boundary so neighboring digits don't snap early
        const slot = el('span', 'tk-slot');
        const reel = el('span', `tk-reel ${dir}`);
        if (dir === 'up') reel.append(el('span', null, a), el('span', null, '\u00a0'));
        else reel.append(el('span', null, '\u00a0'), el('span', null, a));
        slot.appendChild(reel);
        frag.appendChild(slot);
        continue;
      }
      if (a === b || !/\d/.test(b)) {
        frag.appendChild(el('span', 'tk-static', b));
      } else {
        const slot = el('span', 'tk-slot');
        const reel = el('span', `tk-reel ${dir}`);
        const oldCh = a === ' ' ? '\u00a0' : a;
        if (dir === 'up') {
          reel.append(el('span', null, oldCh), el('span', null, b));
        } else {
          reel.append(el('span', null, b), el('span', null, oldCh));
        }
        slot.appendChild(reel);
        frag.appendChild(slot);
      }
    }
    elNode.appendChild(frag);
    elNode.classList.remove('tk-bump');
    void elNode.offsetWidth;
    elNode.classList.add('tk-bump');

    // Settle back to plain lightweight text once both the 340ms roll and 650ms glow finish cleanly
    const tid = setTimeout(() => {
      tickerTimers.delete(elNode);
      if (elNode.dataset.numVal === String(end)) {
        elNode.textContent = nextStr;
        elNode.classList.remove('tk-bump');
      }
    }, 680);
    tickerTimers.set(elNode, tid);
  }

  let toastTimer = null;
  function showToast(msg, isFault) {
    const t = $('toast');
    t.textContent = msg;
    t.classList.toggle('fault', !!isFault);
    t.classList.remove('hidden');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => t.classList.add('hidden'), isFault ? 6000 : 2400);
  }
  const errText = (err) => String((err && err.message) || err || 'unknown error');
  const reportFault = (what) => (err) => showToast(`${what}: ${errText(err)}`, true);

  async function copyText(text, label) {
    try {
      await navigator.clipboard.writeText(text);
      showToast(`COPIED ${label}`);
    } catch (err) {
      reportFault('COPY FAILED')(err);
    }
  }

  // ---- SAFE AST-LIKE MARKDOWN RENDERER (100% DOM NODES, ZERO innerHTML!) ----
  function appendInlineMd(parent, text) {
    const re = /(`[^`]+`|\[[^\]\n]+\]\([^)\n]+\)|\*\*[^*]+\*\*|\*(?=\S)[^*\n]*[^*\s]\*)/g;
    let last = 0, m;
    while ((m = re.exec(text)) !== null) {
      if (m.index > last) parent.appendChild(document.createTextNode(text.slice(last, m.index)));
      const tok = m[0];
      if (tok.startsWith('`')) parent.appendChild(el('code', '', tok.slice(1, -1)));
      else if (tok.startsWith('[')) {
        const split = tok.indexOf('](');
        const label = tok.slice(1, split);
        const href = tok.slice(split + 2, -1);
        const linkEl = el('span', 'md-link', label);
        linkEl.title = href;
        parent.appendChild(linkEl);
      } else if (tok.startsWith('**')) parent.appendChild(el('strong', '', tok.slice(2, -2)));
      else if (tok.startsWith('*')) parent.appendChild(el('em', '', tok.slice(1, -1)));
      last = m.index + tok.length;
    }
    if (last < text.length) parent.appendChild(document.createTextNode(text.slice(last)));
  }

  function isMdTableSep(line) {
    return /^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)+\|?\s*$/.test(line || '');
  }

  function splitMdTableRow(line) {
    let s = line.trim();
    if (s.startsWith('|')) s = s.slice(1);
    if (s.endsWith('|')) s = s.slice(0, -1);
    return s.split('|').map((c) => c.trim());
  }

  function renderSafeMarkdown(rawText) {
    const frag = el('div', 'reader-md');
    const lines = String(rawText || '').replace(/\r\n/g, '\n').split('\n');
    let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      if (line.trim().startsWith('```')) {
        const lang = line.trim().slice(3).trim();
        const codeLines = [];
        i++;
        while (i < lines.length && !lines[i].trim().startsWith('```')) { codeLines.push(lines[i]); i++; }
        if (lang) {
          const wrap = el('div', 'md-code-wrap');
          wrap.append(el('div', 'md-code-lang', lang), el('pre', '', codeLines.join('\n')));
          frag.appendChild(wrap);
        } else {
          frag.appendChild(el('pre', '', codeLines.join('\n')));
        }
        i++; continue;
      }
      if (/^\s*---+\s*$/.test(line)) { frag.appendChild(el('hr')); i++; continue; }
      if (/^#{1,6}\s+/.test(line)) {
        const hd = el('h3'); appendInlineMd(hd, line.replace(/^#{1,6}\s+/, '')); frag.appendChild(hd); i++; continue;
      }
      if (line.includes('|') && i + 1 < lines.length && isMdTableSep(lines[i + 1])) {
        const wrap = el('div', 'md-table-wrap');
        const tbl = el('table', 'md-table');
        const thead = el('thead');
        const htr = el('tr');
        splitMdTableRow(line).forEach((cell) => {
          const th = el('th'); appendInlineMd(th, cell); htr.appendChild(th);
        });
        thead.appendChild(htr);
        tbl.appendChild(thead);
        const tbody = el('tbody');
        i += 2;
        while (i < lines.length && lines[i].trim() !== '' && lines[i].includes('|')) {
          const tr = el('tr');
          splitMdTableRow(lines[i]).forEach((cell) => {
            const td = el('td'); appendInlineMd(td, cell); tr.appendChild(td);
          });
          tbody.appendChild(tr);
          i++;
        }
        tbl.appendChild(tbody);
        wrap.appendChild(tbl);
        frag.appendChild(wrap);
        continue;
      }
      if (/^\s*>/.test(line)) {
        const quoted = [];
        while (i < lines.length && /^\s*>/.test(lines[i])) { quoted.push(lines[i].replace(/^\s*>\s?/, '')); i++; }
        const bq = el('blockquote'); appendInlineMd(bq, quoted.join(' ')); frag.appendChild(bq); continue;
      }
      if (/^\s*\d+\.\s+/.test(line)) {
        const ol = el('ol');
        ol.start = parseInt(line, 10); // items split by blank lines keep their own number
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

    // Sweeping primary radar scan x-coordinate + subtle phase-drifting prismatic shimmer
    const scanX = ((t * 0.14) % 1.38) - 0.16; // normalized -0.16 .. 1.22
    const phase = Math.sin(t * 0.28) * 0.08;

    // Shared prismatic gradients (exact Kiroku Chronicle progress-bar colorways, zero per-segment alloc!)
    const makePrismGrad = (alpha, bright = false) => {
      const g = ctx.createLinearGradient(w * (0.08 + phase), 0, w * (0.94 + phase), 0);
      if (isLight) {
        g.addColorStop(0.00, `rgba(15, 118, 110, ${(alpha * (bright ? 0.86 : 0.68)).toFixed(3)})`);
        g.addColorStop(0.45, `rgba(51, 65, 85, ${(alpha * (bright ? 0.78 : 0.60)).toFixed(3)})`);
        g.addColorStop(0.82, `rgba(180, 83, 9, ${(alpha * (bright ? 0.76 : 0.56)).toFixed(3)})`);
        g.addColorStop(1.00, `rgba(15, 118, 110, ${(alpha * (bright ? 0.80 : 0.62)).toFixed(3)})`);
      } else {
        g.addColorStop(0.00, `rgba(62, 232, 168, ${(alpha * (bright ? 0.92 : 0.72)).toFixed(3)})`);
        g.addColorStop(0.30, `rgba(24, 236, 255, ${alpha.toFixed(3)})`);
        g.addColorStop(0.64, `rgba(96, 165, 250, ${alpha.toFixed(3)})`);
        g.addColorStop(1.00, `rgba(234, 94, 255, ${(alpha * (bright ? 0.98 : 0.84)).toFixed(3)})`);
      }
      return g;
    };

    const pulseBloomGrad = makePrismGrad(isLight ? 0.24 : 0.34, true);
    const pulseCoreGrad = makePrismGrad(isLight ? 0.88 : 0.96, true);
    // White-hot traveling specular shimmer centered on scanX (matching prismLaserSweep!)
    const specX = scanX * w;
    const specSpan = Math.max(46, w * 0.042);
    const specGrad = ctx.createLinearGradient(specX - specSpan, 0, specX + specSpan, 0);
    specGrad.addColorStop(0.0, 'rgba(255, 255, 255, 0)');
    specGrad.addColorStop(0.5, isLight ? 'rgba(255, 255, 255, 0.78)' : 'rgba(255, 255, 255, 0.94)');
    specGrad.addColorStop(1.0, 'rgba(255, 255, 255, 0)');

    // LAYER 1: Crisp RESEED halftone dot-matrix wave ribbon (batched by prismatic band!)
    const dotCols = Math.floor(w / 12);
    const dotRows = Math.floor(h / 9);
    const dimDots = [];
    const cyanDots = [];
    const magDots = [];
    const emDots = [];
    for (let x = 0; x < dotCols; x++) {
      const nx = x / Math.max(1, dotCols);
      const scanBoost = Math.exp(-Math.pow((nx - scanX) / 0.085, 2));
      for (let y = 0; y < dotRows; y++) {
        const ny = y / Math.max(1, dotRows);
        const wave = Math.sin(nx * 6.8 + ny * 2.0 + t * 0.65) * 0.52
          + Math.cos(nx * 13.0 - ny * 4.0 - t * 0.42) * 0.48;
        const band = Math.exp(-Math.pow((ny - (0.56 + wave * 0.22)) / 0.22, 2));
        if (band < 0.20) continue;
        const px = x * 12 + 4;
        const py = y * 9 + 4;
        if ((nx > 0.24 && band > 0.70) || scanBoost > 0.34) {
          const u = nx + phase;
          if (u > 0.66) magDots.push([px, py]);
          else if (u < 0.34) emDots.push([px, py]);
          else cyanDots.push([px, py]);
        } else {
          dimDots.push([px, py]);
        }
      }
    }
    ctx.fillStyle = isLight ? 'rgba(20, 23, 31, 0.11)' : 'rgba(215, 230, 250, 0.15)';
    for (let i = 0; i < dimDots.length; i++) ctx.fillRect(dimDots[i][0], dimDots[i][1], 1.5, 1.5);
    ctx.fillStyle = isLight ? 'rgba(15, 118, 110, 0.36)' : 'rgba(62, 232, 168, 0.46)';
    for (let i = 0; i < emDots.length; i++) ctx.fillRect(emDots[i][0], emDots[i][1], 2.2, 2.2);
    ctx.fillStyle = isLight ? 'rgba(51, 65, 85, 0.34)' : 'rgba(24, 236, 255, 0.52)';
    for (let i = 0; i < cyanDots.length; i++) ctx.fillRect(cyanDots[i][0], cyanDots[i][1], 2.2, 2.2);
    ctx.fillStyle = isLight ? 'rgba(180, 83, 9, 0.34)' : 'rgba(234, 94, 255, 0.52)';
    for (let i = 0; i < magDots.length; i++) ctx.fillRect(magDots[i][0], magDots[i][1], 2.2, 2.2);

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
        const scan = Math.exp(-Math.pow((nx - scanX) / 0.085, 2));
        rowPts.push({ sx, sy, rz, elev, scan, nx });
      }
      pts.push(rowPts);
    }

    // Horizontal wireframe contours with prismatic colorway + white-hot shimmering laser sweep!
    for (let r = 0; r < rows; r++) {
      const depthAlpha = 0.11 + (r / rows) * 0.34;
      ctx.lineWidth = r % 3 === 0 ? 1.25 : 0.85;
      ctx.beginPath();
      for (let c = 0; c < cols; c++) {
        const p = pts[r][c];
        if (c === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
      }
      ctx.strokeStyle = makePrismGrad(depthAlpha * (isLight ? 0.76 : 0.84));
      ctx.stroke();

      // Fast zero-shadowBlur prismatic radar-pulse bloom + traveling white-hot laser specular core!
      ctx.beginPath();
      let hasPulse = false;
      for (let c = 0; c < cols - 1; c++) {
        const p1 = pts[r][c], p2 = pts[r][c + 1];
        if (Math.max(p1.scan, p2.scan) < 0.26) continue;
        hasPulse = true;
        ctx.moveTo(p1.sx, p1.sy);
        ctx.lineTo(p2.sx, p2.sy);
      }
      if (hasPulse) {
        if (!isLight) {
          ctx.lineWidth = 5.2;
          ctx.strokeStyle = pulseBloomGrad;
          ctx.stroke();
        }
        ctx.lineWidth = 1.85;
        ctx.strokeStyle = pulseCoreGrad;
        ctx.stroke();
        // Shimmering white-hot specular beam riding the crest of the radar sweep
        ctx.lineWidth = 1.35;
        ctx.strokeStyle = specGrad;
        ctx.stroke();
      }
    }

    // Cross-grid depth struts (subtle cool tint, brightening slightly under the radar sweep)
    ctx.lineWidth = 0.8;
    for (let c = 0; c < cols; c += 2) {
      let colScan = 0;
      ctx.beginPath();
      for (let r = 0; r < rows; r++) {
        const p = pts[r][c];
        if (p.scan > colScan) colScan = p.scan;
        if (r === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
      }
      const sa = (isLight ? 0.08 : 0.11) + colScan * (isLight ? 0.14 : 0.22);
      ctx.strokeStyle = isLight ? `rgba(17, 21, 29, ${sa.toFixed(3)})` : `rgba(195, 222, 255, ${sa.toFixed(3)})`;
      ctx.stroke();
    }

    // Prismatic elevation crest diamonds + white-hot specular crosshair glints when laser hits peaks!
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        const p = pts[r][c];
        const intensity = Math.max(p.elev - 0.54, 0) * 1.45 + p.scan * 0.82;
        if (intensity < 0.22) continue;
        const a = Math.min(0.98, intensity);
        const u = p.nx + phase;
        let col;
        if (p.elev > 0.86 && c % 4 === 0) {
          col = isLight ? `rgba(143, 78, 0, ${a.toFixed(3)})` : `rgba(255, 190, 59, ${a.toFixed(3)})`;
        } else if (u > 0.65) {
          col = isLight ? `rgba(154, 27, 181, ${a.toFixed(3)})` : `rgba(234, 94, 255, ${a.toFixed(3)})`;
        } else if (u < 0.30) {
          col = isLight ? `rgba(4, 106, 77, ${a.toFixed(3)})` : `rgba(62, 232, 168, ${a.toFixed(3)})`;
        } else {
          col = isLight ? `rgba(0, 100, 130, ${a.toFixed(3)})` : `rgba(24, 236, 255, ${a.toFixed(3)})`;
        }
        ctx.fillStyle = col;
        const sz = p.scan > 0.45 ? 3.4 : 2.3;
        ctx.fillRect(p.sx - sz * 0.5, p.sy - sz * 0.5, sz, sz);
        if (p.scan > 0.52 && p.elev > 0.52) {
          ctx.fillRect(p.sx - 6, p.sy - 0.5, 12, 1);
          ctx.fillRect(p.sx - 0.5, p.sy - 6, 1, 12);
          if (!isLight && p.scan > 0.72) {
            ctx.fillStyle = 'rgba(255, 255, 255, 0.92)';
            ctx.fillRect(p.sx - 1.2, p.sy - 1.2, 2.4, 2.4);
          }
        }
      }
    }
  }

  // ---- REAL SCHEMA V5 EPISTEMIC & EVIDENCE GENEALOGY PALETTE (ZERO MOCKS!) ----
  const EVIDENCE_REL_TYPES = new Set([
    'observed_directly',
    'derived_from',
    'independently_reproduced',
    'contradicts',
    'supersedes',
  ]);

  const EPISTEMIC_TOKENS = {
    confirmed: 'emerald', inferred: 'cyan', speculation: 'amber', refuted: 'orange',
    parked: 'magenta', reopened: 'lime', closed: 'text-muted', active: 'sky',
  };
  const EVIDENCE_TOKENS = {
    independently_reproduced: 'emerald', observed_directly: 'cyan', derived_from: 'amber',
    contradicts: 'orange', supersedes: 'magenta', caused_by: 'cyan',
  };
  const epistemicColor = (status) => token(EPISTEMIC_TOKENS[(status || '').toLowerCase()] || 'text-muted');
  const evidenceEdgeColor = (relType) => token(EVIDENCE_TOKENS[relType] || 'amber');

  function makeEpistemicBadge(status, isInvestigation, { compact = false, hasEvidenceRef = true, evidenceBasis = null } = {}) {
    if (!status) return null;
    const norm = String(status).toLowerCase();
    const unbackedConfirmed = !isInvestigation && norm === 'confirmed' && !hasEvidenceRef;
    const baseCls = isInvestigation
      ? `epi-pill inv-${norm}`
      : (unbackedConfirmed ? 'epi-pill epi-unbacked' : `epi-pill epi-${norm}`);
    const cls = compact ? `${baseCls} compact` : baseCls;
    const label = unbackedConfirmed
      ? (compact ? 'CONFIRMED?' : 'CONFIRMED · UNBACKED')
      : norm.toUpperCase();
    const badge = el('span', cls, label);
    const tips = [];
    if (unbackedConfirmed) tips.push('Tagged confirmed without evidence_ref');
    if (!isInvestigation && evidenceBasis) tips.push(`basis:${evidenceBasis}`);
    if (tips.length) badge.title = tips.join(' · ');
    return badge;
  }

  function nodeRigorLabel(n) {
    const parts = [];
    if (n.epistemic_status) parts.push(n.epistemic_status.toUpperCase());
    if (n.investigation_status && n.investigation_status !== 'active') {
      parts.push(n.investigation_status.toUpperCase());
    }
    return parts.join(' · ');
  }

  function build3DNodeCoords(gData) {
    const coords = new Map();
    const golden = Math.PI * (3 - Math.sqrt(5));

    if (state.graphAllMode && gData.nodes.length > 40) {
      // 3-ARM LOGARITHMIC GALAXY SPIRAL / NEBULA LAYOUT
      // Group by connected component first so causal webs form luminous star clusters along balanced arms.
      const adj = new Map();
      const degMap = new Map();
      gData.nodes.forEach((n) => { adj.set(n.id, []); degMap.set(n.id, 0); });
      gData.edges.forEach((e) => {
        if (adj.has(e.src_id) && adj.has(e.target_id)) {
          adj.get(e.src_id).push(e.target_id);
          adj.get(e.target_id).push(e.src_id);
          degMap.set(e.src_id, (degMap.get(e.src_id) || 0) + 1);
          degMap.set(e.target_id, (degMap.get(e.target_id) || 0) + 1);
        }
      });

      const nodeById = new Map(gData.nodes.map((n) => [n.id, n]));
      const visited = new Set();
      const components = [];
      gData.nodes.forEach((n) => {
        if (visited.has(n.id)) return;
        const comp = [];
        const stack = [n.id];
        visited.add(n.id);
        while (stack.length) {
          const cur = stack.pop();
          comp.push(nodeById.get(cur));
          (adj.get(cur) || []).forEach((nb) => {
            if (!visited.has(nb)) { visited.add(nb); stack.push(nb); }
          });
        }
        components.push(comp);
      });
      components.sort((a, b) => b.length - a.length);

      const ARM_COUNT = 3;
      const arms = Array.from({ length: ARM_COUNT }, () => []);
      components.forEach((comp) => {
        // Place large connected clusters together on the lightest arm for 360-deg visual balance
        let bestArm = 0;
        for (let a = 1; a < ARM_COUNT; a++) {
          if (arms[a].length < arms[bestArm].length) bestArm = a;
        }
        comp.forEach((n) => arms[bestArm].push(n));
      });

      const hash01 = (str, salt) => {
        let h = 2166136261 ^ salt;
        for (let i = 0; i < str.length; i++) {
          h ^= str.charCodeAt(i);
          h = Math.imul(h, 16777619);
        }
        return ((h >>> 0) % 10000) / 10000;
      };

      arms.forEach((list, armIdx) => {
        // Prominent hubs & chapters gravitate toward the luminous galactic core; outer episodes sweep out along the spiral arm
        list.sort((a, b) => {
          const score = (n) => (degMap.get(n.id) || 0) * 3 + (n.kind === 'chapter' ? 4 : 0) + (n.hop === 0 ? 5 : 0);
          return score(b) - score(a);
        });
        const baseArmAngle = (armIdx / ARM_COUNT) * Math.PI * 2;
        const count = Math.max(1, list.length - 1);
        list.forEach((n, i) => {
          const u = i / count; // 0 = core, 1 = outer nebula rim
          const rCurve = Math.pow(u, 0.72);
          const j1 = hash01(n.id, 17) - 0.5;
          const j2 = hash01(n.id, 53) - 0.5;
          const j3 = hash01(n.id, 97) - 0.5;
          const armWidth = 0.28 + 0.52 * u;
          const radius = Math.max(24, 42 + rCurve * 388 + j1 * (32 + 54 * u));
          const spiralTwist = 2.65 * Math.pow(u, 0.86);
          const theta = baseArmAngle + spiralTwist + j2 * armWidth;
          // Galactic bulge thick near core (+-82), flattening smoothly into a graceful cosmic disk (+-28) at outer arms
          const bulgeThickness = 82 * Math.exp(-u * 2.2) + 28;
          const y = j3 * 2 * bulgeThickness;
          coords.set(n.id, {
            x: Math.cos(theta) * radius,
            y,
            z: Math.sin(theta) * radius,
          });
        });
      });

      // Gentle 5-iteration spring attraction along causal edges so linked clusters visually cohere along the spiral arms
      for (let iter = 0; iter < 5; iter++) {
        gData.edges.forEach((e) => {
          const a = coords.get(e.src_id);
          const b = coords.get(e.target_id);
          if (!a || !b) return;
          const pull = 0.16;
          const mx = (a.x + b.x) * 0.5, my = (a.y + b.y) * 0.5, mz = (a.z + b.z) * 0.5;
          a.x += (mx - a.x) * pull; a.y += (my - a.y) * pull; a.z += (mz - a.z) * pull;
          b.x += (mx - b.x) * pull; b.y += (my - b.y) * pull; b.z += (mz - b.z) * pull;
        });
      }
      return coords;
    }

    // MULTI-HOP FOCUSED ORBITAL MODE (1..4 concentric shells)
    const hopRadii = [0, 175, 295, 410, 520];
    const hopTiltY = [0, 0.74, 0.78, 0.72, 0.66];
    const byHop = new Map();
    gData.nodes.forEach((n) => {
      const h = Math.max(0, Math.min(4, Number(n.hop) || 0));
      if (!byHop.has(h)) byHop.set(h, []);
      byHop.get(h).push(n);
    });
    (byHop.get(0) || []).forEach((n) => coords.set(n.id, { x: 0, y: 0, z: 0 }));
    for (let h = 1; h <= 4; h++) {
      const list = byHop.get(h) || [];
      if (!list.length) continue;
      const R = hopRadii[h];
      const yScale = hopTiltY[h];
      const phase = h * 7;
      list.forEach((n, i) => {
        const y = list.length === 1 ? 0 : 1 - (i / Math.max(1, list.length - 1)) * 2;
        const radiusAtY = Math.sqrt(Math.max(0, 1 - y * y));
        const theta = golden * (i + phase);
        coords.set(n.id, {
          x: Math.cos(theta) * radiusAtY * R,
          y: y * R * yScale,
          z: Math.sin(theta) * radiusAtY * R,
        });
      });
    }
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
    const { yaw, pitch, zoom, panX = 0, panY = 0 } = state.orbit;
    const cy = Math.cos(yaw), sy = Math.sin(yaw);
    const cp = Math.cos(pitch), sp = Math.sin(pitch);

    const x1 = pt.x * cy - pt.z * sy;
    const z1 = pt.x * sy + pt.z * cy;
    const y2 = pt.y * cp - z1 * sp;
    const z2 = pt.y * sp + z1 * cp;

    const fov = 720 * zoom;
    const camDist = state.graphAllMode ? 880 : (640 + Math.max(0, state.graphMaxHops - 2) * 115);
    const denom = Math.max(110, camDist + z2);
    const scale = fov / denom;
    return {
      sx: w * 0.5 + panX + x1 * scale,
      sy: h * 0.5 + panY + y2 * scale,
      z: z2,
      scale,
    };
  }

  function draw3DConstellation(dt) {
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

    if (state.graph3dMode && !state.orbit.dragging && !state.orbit.hoverId) {
      // Stately cosmic orbit (50% slower for calm readability)
      state.orbit.yaw += dt * 0.105;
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
    if (isFull) {
      // Subtle volumetric galactic core + 3 spiral arm nebula washes (fast GPU radial gradients)
      const nebulae = [
        { pt: { x: 0, y: 0, z: 0 }, rad: 245, col: isLight ? 'rgba(15, 118, 110, 0.06)' : 'rgba(56, 232, 255, 0.075)' },
        { pt: { x: 185, y: 6, z: 95 }, rad: 190, col: isLight ? 'rgba(3, 105, 161, 0.045)' : 'rgba(99, 102, 241, 0.055)' },
        { pt: { x: -165, y: -8, z: 120 }, rad: 190, col: isLight ? 'rgba(126, 34, 206, 0.04)' : 'rgba(217, 70, 239, 0.05)' },
        { pt: { x: -20, y: 8, z: -205 }, rad: 195, col: isLight ? 'rgba(15, 118, 110, 0.045)' : 'rgba(62, 232, 168, 0.05)' },
        { pt: { x: 260, y: -6, z: -135 }, rad: 165, col: isLight ? 'rgba(180, 83, 9, 0.035)' : 'rgba(245, 158, 11, 0.042)' },
        { pt: { x: -255, y: 4, z: -115 }, rad: 165, col: isLight ? 'rgba(15, 118, 110, 0.04)' : 'rgba(56, 232, 255, 0.045)' },
      ];
      ctx.save();
      nebulae.forEach(({ pt, rad, col }) => {
        const p = projectGraphPoint(pt, w, h);
        const sr = Math.max(40, rad * p.scale);
        const grad = ctx.createRadialGradient(p.sx, p.sy, 0, p.sx, p.sy, sr);
        grad.addColorStop(0, col);
        grad.addColorStop(1, 'rgba(0,0,0,0)');
        ctx.fillStyle = grad;
        ctx.beginPath();
        ctx.arc(p.sx, p.sy, sr, 0, Math.PI * 2);
        ctx.fill();
      });
      ctx.restore();
      drawOrbitalRing(200, 0, 0, pal.ring1, true);
      drawOrbitalRing(415, 0, 0, pal.ring2, true);
    } else {
      drawOrbitalRing(175, 0, 0, pal.ring1, false);
      if (state.graphMaxHops >= 2) drawOrbitalRing(295, 0.24, -0.16, pal.ring2, true);
      if (state.graphMaxHops >= 3) drawOrbitalRing(410, -0.18, 0.22, pal.ring3, true);
      if (state.graphMaxHops >= 4) drawOrbitalRing(520, 0.14, -0.24, pal.ring3, true);
      if (state.graph3dMode && state.graphMaxHops <= 2) drawOrbitalRing(245, Math.PI * 0.42, 0.35, pal.ring3, true);
    }

    const projMap = new Map();
    const projectedList = [];
    let minZ = Infinity;
    let maxZ = -Infinity;
    gData.nodes.forEach((n, idx) => {
      const c = coords.get(n.id) || { x: 0, y: 0, z: 0 };
      const p = projectGraphPoint(c, w, h);
      if (p.z < minZ) minZ = p.z;
      if (p.z > maxZ) maxZ = p.z;
      const item = { node: n, idx, ...p, depthT: 1 };
      projMap.set(n.id, item);
      projectedList.push(item);
    });
    const zSpan = Math.max(140, maxZ - minZ);
    if (state.graph3dMode) {
      projectedList.forEach((it) => {
        // 0 = farthest rear of orbit, 1 = closest forefront to camera
        it.depthT = Math.max(0, Math.min(1, (maxZ - it.z) / zSpan));
      });
    }

    // Build edge-degree lookup for current graph so floating cards & proximity reveal know real hub prominence
    const degMap = new Map();
    gData.edges.forEach((e) => {
      degMap.set(e.src_id, (degMap.get(e.src_id) || 0) + 1);
      degMap.set(e.target_id, (degMap.get(e.target_id) || 0) + 1);
    });

    // In Global galaxy mode, allow mouse proximity to gently illuminate the nearest cluster even when not touching a dot
    let activeFocusId = state.orbit.hoverId;
    if (isFull && !activeFocusId && state.orbit.pointerInside && !state.orbit.dragging) {
      let bestId = null;
      let bestDist = 42;
      for (let i = 0; i < projectedList.length; i++) {
        const it = projectedList[i];
        if (it.depthT < 0.22) continue;
        const d = Math.hypot(it.sx - state.orbit.pointerX, it.sy - state.orbit.pointerY);
        if (d < bestDist) { bestDist = d; bestId = it.node.id; }
      }
      activeFocusId = bestId;
    }

    const focusId = activeFocusId;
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

    // Smooth ~100ms per-node & per-edge transition state (size, contrast, unconnected fadeaway)
    const animK = reduceMotion.matches ? 1 : (1 - Math.exp(-Math.min(dt, 0.05) / 0.036));
    const nodeAnim = state._nodeAnim || (state._nodeAnim = new Map());
    gData.nodes.forEach((n) => {
      let a = nodeAnim.get(n.id);
      if (!a) {
        a = { vis: 1, emph: state.orbit.selectedId === n.id ? 1 : 0, sel: state.orbit.selectedId === n.id ? 1 : 0 };
        nodeAnim.set(n.id, a);
      }
      const isHover = focusId === n.id;
      const isSel = state.orbit.selectedId === n.id;
      const dimmed = Boolean(focusId && !neighbors.has(n.id));
      const tVis = dimmed ? 0 : 1;
      const tEmph = (isHover || isSel) ? 1 : 0;
      const tSel = isSel ? 1 : 0;
      a.vis += (tVis - a.vis) * animK;
      a.emph += (tEmph - a.emph) * animK;
      a.sel += (tSel - a.sel) * animK;
    });

    // 2. Causal beams + traveling packets. Edges sharing a style go into one path, and bloom is a
    // wide translucent under-stroke, so there is no per-edge state change or shadowBlur.
    const beams = new Map();
    const packets = [];
    const beamLabels = [];
    gData.edges.forEach((e, idx) => {
      const a = projMap.get(e.src_id);
      const b = projMap.get(e.target_id);
      if (!a || !b) return;
      const isEvidence = EVIDENCE_REL_TYPES.has(e.rel_type);
      const strong = isEvidence || e.rel_type === 'caused_by';
      const hot = !!focusId && (e.src_id === focusId || e.target_id === focusId);
      const connected = !focusId || hot;
      const animA = nodeAnim.get(e.src_id);
      const animB = nodeAnim.get(e.target_id);
      const edgeVis = (animA && animB) ? Math.min(animA.vis, animB.vis) : 1;
      const color = (state.evidenceOverlay && isEvidence)
        ? evidenceEdgeColor(e.rel_type)
        : (e.rel_type === 'caused_by' ? pal.caused : pal.linked);
      const zoomEdgeBoost = isFull ? Math.max(0, Math.min(0.32, (state.orbit.zoom - 1.0) * 0.16)) : 0;
      const baseAlpha = isFull
        ? (strong ? (0.30 + zoomEdgeBoost) : (0.18 + zoomEdgeBoost * 0.8))
        : (strong ? 0.86 : 0.65);
      const rawAlpha = hot
        ? baseAlpha + (0.94 - baseAlpha) * edgeVis
        : (isFull ? 0.08 : 0.14) + (baseAlpha - (isFull ? 0.08 : 0.14)) * edgeVis;
      const alpha = Math.round(rawAlpha * 25) / 25;
      const width = hot ? 2.1 : (strong ? (isFull ? 1.25 : 1.9) : (isFull ? 0.85 : 1.3));
      const dash = !strong ? '4,4' : (e.rel_type === 'contradicts' || e.rel_type === 'supersedes' ? '6,3' : '');
      const glow = pal.bloom && strong && edgeVis > 0.4 && (!isFull || hot);
      const key = `${color}|${alpha}|${width}|${dash}|${glow}`;
      if (!beams.has(key)) beams.set(key, { color, alpha, width, dash, glow, segs: [] });
      beams.get(key).segs.push(a, b);

      // Every edge carries a packet in 2-hop mode; every third one in the full constellation
      if (connected && (!isFull || focusId || idx % 3 === 0)) {
        const u = (state.time * (strong ? 0.48 : 0.32) + idx * 0.19) % 1;
        packets.push(a.sx + (b.sx - a.sx) * u, a.sy + (b.sy - a.sy) * u);
      }
      // Relation names only for the hovered node; the on-stage legend covers the rest
      if (state.evidenceOverlay && isEvidence && hot) {
        beamLabels.push([e.rel_type, color, (a.sx + b.sx) * 0.5, (a.sy + b.sy) * 0.5 - 5]);
      }
    });

    ctx.save();
    [...beams.values()].sort((x, y) => x.alpha - y.alpha).forEach((beam) => {
      ctx.beginPath();
      for (let i = 0; i < beam.segs.length; i += 2) {
        ctx.moveTo(beam.segs[i].sx, beam.segs[i].sy);
        ctx.lineTo(beam.segs[i + 1].sx, beam.segs[i + 1].sy);
      }
      ctx.strokeStyle = beam.color;
      ctx.setLineDash(beam.dash ? beam.dash.split(',').map(Number) : []);
      if (beam.glow) {
        ctx.globalAlpha = beam.alpha * 0.16;
        ctx.lineWidth = beam.width + 6;
        ctx.stroke();
        ctx.globalAlpha = beam.alpha * 0.24;
        ctx.lineWidth = beam.width + 2.6;
        ctx.stroke();
      }
      ctx.globalAlpha = beam.alpha;
      ctx.lineWidth = beam.width;
      ctx.stroke();
    });
    ctx.setLineDash([]);
    ctx.globalAlpha = isFull && !focusId ? 0.5 : 0.9;
    ctx.fillStyle = pal.packet;
    for (let i = 0; i < packets.length; i += 2) ctx.fillRect(packets[i] - 1.6, packets[i + 1] - 1.6, 3.2, 3.2);
    ctx.globalAlpha = 1;
    ctx.font = '700 9px "Kiroku Mono", "SF Mono", "Cascadia Mono", Consolas, monospace';
    ctx.textAlign = 'center';
    beamLabels.forEach(([text, color, x, y]) => { ctx.fillStyle = color; ctx.fillText(text, x, y); });
    ctx.restore();

    // 3. Depth-sort ALL nodes back-to-front (bringing hovered / selected nodes cleanly to the forefront!)
    const nodeRank = (it) => (state.orbit.hoverId === it.node.id ? 2 : state.orbit.selectedId === it.node.id ? 1 : 0);
    projectedList.sort((a, b) => (nodeRank(a) - nodeRank(b)) || (b.z - a.z));
    state.projected3d = projectedList;

    const labelQueue = [];

    projectedList.forEach((item) => {
      const { node: n, sx, sy, scale, depthT } = item;
      const accent = colorFor(n.author_agent);
      const isCenter = n.id === gData.center_id;
      const isHub = n.hop === 0;
      const isChapter = n.kind === 'chapter';
      const isHover = state.orbit.hoverId === n.id;
      const isSel = state.orbit.selectedId === n.id;
      const anim = nodeAnim.get(n.id) || { vis: 1, emph: 0, sel: 0 };
      const vis = anim.vis;
      const emph = anim.emph;
      const selT = anim.sel;

      // Real 3D orbital depth: nodes shrink & subtly fade in the rear, grow in the forefront,
      // and smoothly pop to full forefront scale + opacity on hover/click!
      const rawDepthAlpha = state.graph3dMode ? (0.34 + 0.66 * Math.pow(depthT, 0.85)) : 1;
      const effDepthAlpha = rawDepthAlpha + (1 - rawDepthAlpha) * emph;
      const nodeAlpha = effDepthAlpha * (0.24 + 0.76 * vis);

      const restR = isFull
        ? (isCenter ? 10.5 : isChapter ? 6.2 : isHub ? 5.8 : n.hop === 1 ? 4.2 : 3.0)
        : (isCenter ? 14.5 : n.hop === 1 ? 10 : n.hop === 2 ? 7.5 : n.hop === 3 ? 6.0 : 5.0);
      const orbitNodeScale = state.graph3dMode ? (0.62 + 0.66 * depthT) : 1;
      const maxNodeScale = state.graph3dMode ? 1.36 : 1.18;
      const effNodeScale = orbitNodeScale + (maxNodeScale - orbitNodeScale) * emph;
      const zoomFactor = Math.max(0.65, Math.min(1.45, state.orbit.zoom));
      const r = restR * effNodeScale * (state.graph3dMode ? zoomFactor : Math.max(0.55, Math.min(1.5, scale)));

      ctx.save();
      ctx.globalAlpha = nodeAlpha;

      // Fast concentric halo bloom (smoothly scales with vis + emph)
      if (pal.bloom && (isHub || isChapter || emph > 0.05 || !isFull)) {
        ctx.fillStyle = accent;
        ctx.globalAlpha = nodeAlpha * (0.18 + (isCenter ? 0.14 : 0) + emph * 0.24) * (0.25 + 0.75 * vis);
        const hr = r * (1.8 + (isCenter ? 0.35 : 0) + emph * 0.5);
        ctx.beginPath();
        ctx.moveTo(sx, sy - hr); ctx.lineTo(sx + hr, sy);
        ctx.lineTo(sx, sy + hr); ctx.lineTo(sx - hr, sy);
        ctx.closePath();
        ctx.fill();
        ctx.globalAlpha = nodeAlpha;
      }

      // Crisp selection reticle ring (smoothly animates in/out over 100ms)
      if (selT > 0.02) {
        const rr = r + 3.5 + selT * 3.5;
        ctx.save();
        ctx.strokeStyle = accent;
        ctx.lineWidth = 1.8;
        ctx.globalAlpha = nodeAlpha * 0.9 * selT;
        ctx.beginPath();
        ctx.moveTo(sx, sy - rr); ctx.lineTo(sx + rr, sy);
        ctx.lineTo(sx, sy + rr); ctx.lineTo(sx - rr, sy);
        ctx.closePath();
        ctx.stroke();
        ctx.restore();
      }

      if (pal.bloom && (isCenter || emph > 0.08)) {
        ctx.shadowColor = accent;
        ctx.shadowBlur = (isCenter ? 14 : 0) + emph * 16;
      }

      // Crisp faceted diamond (chapters = crisp square, episodes = diamond!)
      if (isChapter) {
        ctx.fillStyle = emph > 0.45 ? accent : pal.nodeBg;
        ctx.fillRect(sx - r, sy - r, r * 2, r * 2);
        ctx.lineWidth = 1.3 + emph * 1.3;
        ctx.strokeStyle = selT > 0.5 ? (isLight ? '#14221e' : '#ffffff') : accent;
        ctx.strokeRect(sx - r, sy - r, r * 2, r * 2);
      } else {
        ctx.beginPath();
        ctx.moveTo(sx, sy - r);
        ctx.lineTo(sx + r, sy);
        ctx.lineTo(sx, sy + r);
        ctx.lineTo(sx - r, sy);
        ctx.closePath();
        ctx.fillStyle = (isCenter || emph > 0.45 || (isFull && n.hop === 2)) ? accent : pal.nodeBg;
        ctx.fill();
        ctx.lineWidth = (isCenter ? 1.9 : 1.2) + emph * 1.1;
        ctx.strokeStyle = selT > 0.5 ? (isLight ? '#14221e' : '#ffffff') : accent;
        ctx.stroke();
      }

      if (r >= 4.8) {
        ctx.fillStyle = (isCenter || emph > 0.45) ? (isLight ? '#ffffff' : '#0b0e14') : accent;
        const cr = Math.max(2.0, r * 0.34);
        ctx.fillRect(sx - cr, sy - cr, cr * 2, cr * 2);
      }
      ctx.restore();

      // Queue HUD callout labels:
      // - 2-hop mode: keep all cards rendered (faint ghost when unconnected).
      // - Global galaxy mode: reveal hovered/selected + neighbors AND progressively surface forefront
      //   cluster cards near the cursor or viewport center as you zoom in!
      const inView = sx > 36 && sx < w - 36 && sy > 36 && sy < h - 54;
      const zoomReveal = isFull && inView && state.orbit.zoom >= 1.22 && depthT >= 0.42;
      const nearCursor = isFull && inView && state.orbit.pointerInside
        && Math.hypot(sx - state.orbit.pointerX, sy - state.orbit.pointerY) < 110 && depthT >= 0.48;
      const showLabel = (!isFull)
        || isHover
        || isSel
        || (focusId && neighbors.has(n.id))
        || zoomReveal
        || nearCursor;
      if (showLabel) labelQueue.push({ item, r, accent, isCenter, isHover, isSel, vis, emph, selT });
    });

    // Helper: wrap title cleanly into up to 2 lines within maxW pixels
    const wrapCardLines = (text, maxW, maxLines) => {
      const words = String(text || '').trim().split(/\s+/).filter(Boolean);
      if (!words.length) return [''];
      const lines = [];
      let cur = '';
      for (let i = 0; i < words.length; i++) {
        const w0 = words[i];
        const cand = cur ? `${cur} ${w0}` : w0;
        if (ctx.measureText(cand).width <= maxW) {
          cur = cand;
        } else if (!cur) {
          lines.push(fitText(w0, ctx.font, maxW));
          if (lines.length === maxLines) return lines;
        } else {
          lines.push(cur);
          if (lines.length === maxLines - 1) {
            const rest = words.slice(i).join(' ');
            lines.push(fitText(rest, ctx.font, maxW));
            return lines;
          }
          cur = w0;
        }
      }
      if (cur && lines.length < maxLines) lines.push(cur);
      return lines;
    };

    // Draw queued HUD callout tags in true back-to-front 3D painter's order (hover/selected pop to forefront!)
    const focusCardBudget = gData.nodes.length <= 28
      ? 60
      : Math.min(28, 16 + Math.max(0, Math.round((state.orbit.zoom - 1.0) * 6)));
    const globalCardBudget = isFull
      ? (focusId
        ? Math.min(10, 6 + Math.max(0, Math.floor((state.orbit.zoom - 1.2) * 2.5)))
        : (state.orbit.zoom >= 1.22
          ? Math.min(12, Math.round(3 + (state.orbit.zoom - 1.15) * 4.2))
          : (state.orbit.pointerInside ? 3 : (state.orbit.selectedId ? 1 : 0))))
      : focusCardBudget;
    const maxLabels = globalCardBudget;
    const refX = state.orbit.pointerInside ? state.orbit.pointerX : w * 0.5;
    const refY = state.orbit.pointerInside ? state.orbit.pointerY : h * 0.5;
    const priorityScore = (l) => {
      if (l.isHover) return 10000;
      if (l.isSel) return 9000;
      if (l.isCenter) return 8500;
      if (focusId && neighbors.has(l.item.node.id)) return 7500 + (degMap.get(l.item.node.id) || 0) * 15;
      const dist = Math.hypot(l.item.sx - refX, l.item.sy - refY);
      const deg = degMap.get(l.item.node.id) || 0;
      const hopBonus = isFull ? 0 : Math.max(0, 3 - (l.item.node.hop || 0)) * 180;
      return hopBonus + l.item.depthT * 320 + deg * 28 - dist * 0.55;
    };
    const rank = (l) => (l.isHover ? 2 : l.isSel ? 1 : 0);
    // Select top candidates first, then paint back-to-front by Z depth (with hover/selected at forefront)
    labelQueue.sort((a, b) => priorityScore(a) - priorityScore(b));
    const selectedQueue = labelQueue.slice(-maxLabels);
    selectedQueue.sort((a, b) => (rank(a) - rank(b)) || (b.item.z - a.item.z));
    const chosen = selectedQueue.map((entry) => {
      const { item, r, isCenter, isSel, emph } = entry;
      const { node: n, sx, sy, depthT } = item;
      const rLabel = state.evidenceOverlay ? nodeRigorLabel(n) : '';
      const deg = degMap.get(n.id) || 0;
      const degTxt = deg > 0 ? `${deg} ${deg === 1 ? 'LINK' : 'LINKS'}` : '';
      const dateTxt = n.date ? n.date.slice(5) : '';
      const hopTxt = isFull ? (n.kind === 'chapter' ? 'CHAPTER' : 'EPISODE') : `HOP ${n.hop}`;
      const tagLeft = rLabel
        ? `${displayNameFor(n.author_agent).toUpperCase()} · ${rLabel}`
        : `${displayNameFor(n.author_agent).toUpperCase()} · ${hopTxt}`;
      const tagRight = [degTxt, dateTxt].filter(Boolean).join(' · ');

      // Keep typography & layout stable so orbiting & hovering smoothly scale the card instead of re-wrapping lines!
      const titleFont = '700 11.5px "Kiroku Sans", -apple-system, "Segoe UI", system-ui, sans-serif';
      const metaFont = '800 9.5px "Kiroku Mono", "SF Mono", "Cascadia Mono", Consolas, monospace';

      const maxTextW = 208;
      ctx.font = titleFont;
      const titleLines = wrapCardLines(n.title, maxTextW, 2);
      const titleW = Math.max(...titleLines.map((ln) => ctx.measureText(ln).width), 0);
      ctx.font = metaFont;
      const metaW = ctx.measureText(tagLeft).width + (tagRight ? ctx.measureText(tagRight).width + 14 : 0);

      const bw = Math.min(258, Math.max(194, Math.max(titleW, metaW) + 22));
      const lineH = 14.5;
      const bh = 25 + titleLines.length * lineH;
      const placeLeft = sx < w * 0.47 && !isCenter && !isSel;
      const bx = Math.max(10, Math.min(w - bw - 10, placeLeft ? (sx - r - 14 - bw) : (sx + r + 14)));
      const by = Math.max(10, Math.min(h - bh - 10, sy - bh * 0.5));
      // True 3D perspective card scaling: 0.74x in rear -> 1.08x in front; hover/click pops to max 1.10x forefront!
      const orbitCardScale = state.graph3dMode ? (0.74 + 0.34 * depthT) : 1;
      const maxCardScale = state.graph3dMode ? 1.10 : 1.085;
      const cardScale = orbitCardScale + (maxCardScale - orbitCardScale) * emph;
      const rawCardDepthAlpha = state.graph3dMode ? (0.40 + 0.60 * Math.pow(depthT, 0.85)) : 1;
      const depthAlpha = rawCardDepthAlpha + (1 - rawCardDepthAlpha) * emph;
      return { ...entry, titleLines, titleFont, metaFont, lineH, tagLeft, tagRight, bw, bh, placeLeft, bx, by, cardScale, depthAlpha };
    });

    // Anti-overlap slot solver for BOTH 2-hop and zoomed-in Global cards so cards never stack illegibly
    if (chosen.length > 1) {
      const floor = h - 46;
      const eased = state._labelEase;
      const placed = [];
      const overlapAmt = (c, y) => {
        let ov = 0;
        for (const p of placed) {
          if (c.bx < p.bx + p.bw + 6 && p.bx < c.bx + c.bw + 6) {
            const dy = (Math.max(c.bh, p.bh) + 5) - Math.abs(y - p.slot);
            if (dy > 0) ov += dy;
          }
        }
        return ov;
      };
      const free = (c, y) => y >= 8 && y + c.bh <= floor && overlapAmt(c, y) === 0;
      [...chosen].sort((a, b) => rank(b) - rank(a) || a.item.node.hop - b.item.node.hop || a.item.idx - b.item.idx).forEach((c) => {
        const id = c.item.node.id;
        const held = eased.get(id) || { want: 0, at: 0, alpha: 1 };
        const reach = rank(c) ? 400 : 220;
        const offsets = [held.want];
        for (let d = 0; d <= reach; d += 8) offsets.push(d, -d);
        let want = offsets.find((d) => free(c, c.by + d));
        if (want === undefined) {
          // Never vanish behind the active node during orbit: pick the least-overlapping valid slot!
          let bestD = 0;
          let bestScore = Infinity;
          for (const d of offsets) {
            const y = c.by + d;
            if (y < 8 || y + c.bh > floor) continue;
            const score = overlapAmt(c, y) * 10 + Math.abs(d) * 0.15;
            if (score < bestScore) { bestScore = score; bestD = d; }
          }
          want = bestD;
        }
        c.hidden = false;
        const k = reduceMotion.matches ? 1 : (1 - Math.exp(-Math.min(dt, 0.05) / 0.045));
        c.slot = c.by + want;
        placed.push(c);
        held.at = held.alpha < 0.05 ? want : held.at + (want - held.at) * k;
        held.want = want;
        held.alpha += (1 - held.alpha) * k;
        eased.set(id, held);
        c.by += held.at;
        c.alpha = held.alpha;
      });
    }

    // Pass 1: Draw ALL leader lines BEHIND every card so no tether line ever cuts across card text!
    chosen.forEach(({ item, r, accent, vis, emph, bw, bh, placeLeft, bx, by, depthAlpha = 1, alpha = 1 }) => {
      if (alpha < 0.03) return;
      const { sx, sy } = item;
      const cardAlpha = alpha * depthAlpha * (0.20 + 0.80 * vis);
      const anchorX = placeLeft ? (bx + bw) : bx;
      const anchorY = by + bh * 0.5;
      ctx.save();
      ctx.globalAlpha = cardAlpha;
      ctx.strokeStyle = accent;
      ctx.lineWidth = 1.1 + emph * 0.75;
      ctx.beginPath();
      ctx.moveTo(placeLeft ? sx - r : sx + r, sy);
      ctx.lineTo(anchorX, anchorY);
      ctx.stroke();
      ctx.restore();
    });

    // Pass 2: Draw ALL floating cards cleanly ON TOP of all leader lines (back-to-front, with hover/selected at forefront)
    const hitLabels = [];
    chosen.forEach(({ item, accent, isCenter, vis, emph, titleLines, titleFont, metaFont, lineH, tagLeft, tagRight, bw, bh, placeLeft, bx, by, cardScale, depthAlpha = 1, alpha = 1 }) => {
      if (alpha < 0.03) return;
      const { node: n } = item;
      const cardAlpha = alpha * depthAlpha * (0.20 + 0.80 * vis);
      // Anchor scale smoothly on the tether edge so the card breathes outward without detaching from its leader line
      const anchorX = placeLeft ? (bx + bw) : bx;
      const anchorY = by + bh * 0.5;
      const scaledW = bw * cardScale;
      const scaledH = bh * cardScale;
      const hitX = placeLeft ? (anchorX - scaledW) : anchorX;
      const hitY = anchorY - scaledH * 0.5;
      if (alpha >= 0.35) hitLabels.push({ node: n, bx: hitX, by: hitY, bw: scaledW, bh: scaledH });

      ctx.save();
      ctx.globalAlpha = cardAlpha;
      ctx.translate(anchorX, anchorY);
      ctx.scale(cardScale, cardScale);
      ctx.translate(-anchorX, -anchorY);

      if (emph > 0.04) {
        ctx.save();
        ctx.shadowColor = isLight ? `rgba(20, 34, 30, ${(0.22 * emph).toFixed(3)})` : accent;
        ctx.shadowBlur = (isLight ? 14 : 18) * emph;
        ctx.shadowOffsetY = isLight ? 4 * emph : 0;
        ctx.fillStyle = isLight
          ? `rgba(255, 255, 255, ${(0.95 + 0.05 * emph).toFixed(3)})`
          : `rgba(13, 19, 32, ${(0.93 + 0.06 * emph).toFixed(3)})`;
        ctx.fillRect(bx, by, bw, bh);
        ctx.restore();
      } else {
        ctx.fillStyle = isLight ? 'rgba(251, 250, 247, 0.94)' : 'rgba(16, 22, 34, 0.92)';
        ctx.fillRect(bx, by, bw, bh);
      }

      ctx.strokeStyle = (emph > 0.25 || isCenter) ? accent : pal.nodeStroke;
      ctx.lineWidth = 1.1 + emph * 1.15;
      ctx.strokeRect(bx, by, bw, bh);

      const railW = 3 + emph * 1.2;
      ctx.fillStyle = accent;
      ctx.fillRect(placeLeft ? bx + bw - railW : bx, by, railW, bh);

      const padL = placeLeft ? 9 : (railW + 8);
      const padR = placeLeft ? (railW + 8) : 9;
      ctx.font = metaFont;
      ctx.fillStyle = accent;
      ctx.fillText(tagLeft, bx + padL, by + 13);
      if (tagRight) {
        ctx.fillStyle = isLight ? '#4c625b' : '#94a3b8';
        ctx.textAlign = 'right';
        ctx.fillText(tagRight, bx + bw - padR, by + 13);
        ctx.textAlign = 'left';
      }

      ctx.fillStyle = emph > 0.45 ? (isLight ? '#0c1815' : '#ffffff') : pal.nodeTitle;
      ctx.font = titleFont;
      titleLines.forEach((ln, idx) => {
        ctx.fillText(ln, bx + padL, by + 27.5 + idx * lineH);
      });
      ctx.restore();
    });
    state.projectedLabels3d = hitLabels;
  }

  // ---- FULL-WINDOW CYBER-MIL 3D STARTUP SPLASH (GEODESIC CORE + DUAL TOPOGRAPHIC TERRAIN + GYRO RINGS) ----
  const BOOT_ICO = (() => {
    const phi = (1 + Math.sqrt(5)) / 2;
    const raw = [
      [-1, phi, 0], [1, phi, 0], [-1, -phi, 0], [1, -phi, 0],
      [0, -1, phi], [0, 1, phi], [0, -1, -phi], [0, 1, -phi],
      [phi, 0, -1], [phi, 0, 1], [-phi, 0, -1], [-phi, 0, 1],
    ];
    const verts = raw.map(([x, y, z]) => {
      const m = Math.hypot(x, y, z);
      return [x / m, y / m, z / m];
    });
    const edges = [];
    for (let i = 0; i < verts.length; i++) {
      for (let j = i + 1; j < verts.length; j++) {
        const d = Math.hypot(verts[i][0] - verts[j][0], verts[i][1] - verts[j][1], verts[i][2] - verts[j][2]);
        if (d < 1.15) edges.push([i, j]);
      }
    }
    const octVerts = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
    const octEdges = [
      [0, 2], [0, 3], [0, 4], [0, 5],
      [1, 2], [1, 3], [1, 4], [1, 5],
      [2, 4], [4, 3], [3, 5], [5, 2],
    ];
    const dust = Array.from({ length: 44 }, (_, i) => {
      const a = i * 2.399963229728653;
      const r = 1.25 + (i % 7) * 0.24;
      const y = ((i * 0.6180339887) % 1 - 0.5) * 1.45;
      const spd = (i % 2 === 0 ? 1 : -1) * (0.14 + (i % 5) * 0.05);
      return { a, r, y, spd, accent: i % 5 === 0 };
    });
    return { verts, edges, octVerts, octEdges, dust };
  })();

  const bootSplash = {
    active: true,
    exiting: false,
    dataReady: false,
    holdInteractive: false,
    inSplashOnboarding: false,
    previewMode: false,
    previewTimers: [],
    agentWatchTimer: null,
    realPct: 0,
    startedAt: performance.now(),
    exitingAt: 0,
    minDurationMs: 620,
    drawnStatic: false,
    finishTimer: null,
  };

  function clearSplashPreviewTimers() {
    bootSplash.previewTimers.forEach((id) => clearTimeout(id));
    bootSplash.previewTimers = [];
  }

  function bootEaseOutCubic(u) {
    const c = Math.max(0, Math.min(1, u));
    return 1 - Math.pow(1 - c, 3);
  }

  function dismissBootSplash(immediate = false) {
    if (!bootSplash.active || bootSplash.exiting) return;
    const elSplash = $('boot-splash');
    if (!elSplash) { bootSplash.active = false; return; }
    clearSplashPreviewTimers();
    if (state.setup && state.setup._savedReal) restoreRealSetupState();
    bootSplash.previewMode = false;
    const dock = $('boot-preview-dock');
    if (dock) dock.classList.add('hidden');
    const elapsed = performance.now() - bootSplash.startedAt;
    const wait = immediate || reduceMotion.matches
      ? 0
      : Math.max(0, bootSplash.minDurationMs - elapsed);
    if (wait > 0) {
      clearTimeout(bootSplash.finishTimer);
      bootSplash.finishTimer = setTimeout(() => dismissBootSplash(true), wait);
      return;
    }
    clearTimeout(bootSplash.finishTimer);
    bootSplash.exiting = true;
    bootSplash.exitingAt = performance.now();
    const bar = $('boot-bar');
    if (bar) {
      bar.style.width = '100%';
      bar.classList.remove('shimmer');
      bar.classList.add('done');
    }
    elSplash.classList.add('exiting');
    setTimeout(() => {
      bootSplash.active = false;
      bootSplash.exiting = false;
      elSplash.classList.add('hidden');
      elSplash.classList.remove('exiting', 'holding', 'onboarding-active');
      const seqEl = $('boot-seq');
      if (seqEl) seqEl.classList.add('hidden');
      if (state._pendingSplashRefresh) {
        state._pendingSplashRefresh = false;
        refreshAll({ background: true });
      }
    }, reduceMotion.matches ? 40 : 360);
  }

  function replayBootSplash() {
    const elSplash = $('boot-splash');
    if (!elSplash) return;
    clearTimeout(bootSplash.finishTimer);
    clearSplashPreviewTimers();
    bootSplash.active = true;
    bootSplash.exiting = false;
    bootSplash.dataReady = true;
    bootSplash.holdInteractive = false;
    bootSplash.previewMode = false;
    bootSplash.startedAt = performance.now();
    bootSplash.exitingAt = 0;
    ensureAnimLoop();
    bootSplash.drawnStatic = false;
    const seqEl = $('boot-seq');
    if (seqEl) seqEl.classList.add('hidden');
    const dock = $('boot-preview-dock');
    if (dock) dock.classList.add('hidden');
    const track = document.querySelector('.boot-track');
    if (track) track.classList.remove('hidden');
    const bar = $('boot-bar');
    if (bar) {
      bar.classList.remove('done', 'shimmer');
      bar.style.width = '0%';
    }
    elSplash.classList.remove('hidden', 'exiting', 'holding', 'onboarding-active', 'revealed');
    void elSplash.offsetWidth;
    elSplash.classList.add('revealed');
    if (reduceMotion.matches) {
      if (bar) { bar.style.width = '100%'; bar.classList.add('done'); }
      bootSplash.finishTimer = setTimeout(() => dismissBootSplash(true), 420);
      return;
    }
    bootSplash.previewTimers.push(
      setTimeout(() => {
        if (!bootSplash.active || bootSplash.exiting || !bar) return;
        bar.classList.add('shimmer');
        bar.style.width = '34%';
      }, 90),
      setTimeout(() => {
        if (!bootSplash.active || bootSplash.exiting || !bar) return;
        bar.style.width = '78%';
      }, 480),
      setTimeout(() => {
        if (!bootSplash.active || bootSplash.exiting || !bar) return;
        bar.classList.remove('shimmer');
        bar.classList.add('done');
        bar.style.width = '100%';
      }, 960)
    );
    bootSplash.finishTimer = setTimeout(() => dismissBootSplash(true), 1340);
  }

  function drawBootSplash3D(now) {
    if (!bootSplash.active) return;
    const canvas = $('boot-canvas');
    if (!canvas) return;
    if (reduceMotion.matches && bootSplash.drawnStatic) return;
    bootSplash.drawnStatic = true;

    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, window.innerWidth);
    const h = Math.max(1, window.innerHeight);
    if (w < 32 || h < 32) { bootSplash.drawnStatic = false; return; }
    if (canvas.width !== Math.floor(w * dpr) || canvas.height !== Math.floor(h * dpr)) {
      canvas.width = Math.floor(w * dpr);
      canvas.height = Math.floor(h * dpr);
    }
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    const isLight = state.theme === 'light';
    const elapsedMs = Math.max(0, now - bootSplash.startedAt);
    const t = reduceMotion.matches ? 0.85 : elapsedMs / 1000;
    const intro = reduceMotion.matches ? 1 : bootEaseOutCubic(elapsedMs / 520);
    const exitFrac = bootSplash.exiting
      ? bootEaseOutCubic((now - bootSplash.exitingAt) / 340)
      : 0;

    // Progress bar is strictly driven by real discrete boot steps (never fake elapsed-time eyecandy).

    const cx = w * 0.5;
    const horizonY = h * 0.50;
    const scanX = ((t * 0.28) % 1.45) - 0.22;
    const waveZ = (t * 0.72) % 1.0;

    // LAYER 1: Crisp horizon halftone dot-matrix ribbon (echoing hero header RESEED DNA)
    const dotStepX = 16;
    const dotStepY = 12;
    const bandTop = Math.floor((horizonY - h * 0.16) / dotStepY);
    const bandBot = Math.ceil((horizonY + h * 0.16) / dotStepY);
    const dotCols = Math.ceil(w / dotStepX);
    const dimDots = [];
    const hiDots = [];
    for (let x = 0; x < dotCols; x++) {
      const nx = x / Math.max(1, dotCols);
      const scanBoost = Math.exp(-Math.pow((nx - scanX) / 0.085, 2));
      for (let y = bandTop; y <= bandBot; y++) {
        const py = y * dotStepY;
        const ny = (py - horizonY) / (h * 0.16);
        const wave = Math.sin(nx * 7.4 + ny * 1.9 + t * 0.9) * 0.52
          + Math.cos(nx * 14.0 - ny * 3.2 - t * 0.55) * 0.48;
        const env = Math.exp(-Math.pow((ny - wave * 0.34) / 0.44, 2));
        if (env < 0.24) continue;
        const px = x * dotStepX + 4;
        if (scanBoost > 0.38 || env > 0.80) hiDots.push(px, py);
        else dimDots.push(px, py);
      }
    }
    ctx.fillStyle = isLight ? 'rgba(17, 21, 29, 0.12)' : 'rgba(190, 215, 248, 0.14)';
    for (let i = 0; i < dimDots.length; i += 2) ctx.fillRect(dimDots[i], dimDots[i + 1], 1.5, 1.5);
    ctx.fillStyle = isLight ? 'rgba(0, 100, 130, 0.42)' : 'rgba(24, 236, 255, 0.46)';
    for (let i = 0; i < hiDots.length; i += 2) ctx.fillRect(hiDots[i], hiDots[i + 1], 2.2, 2.2);

    // LAYER 2: Deep forward-gliding 3D topographic wireframe deck (floor + faint upper canopy echo)
    const cols = Math.max(36, Math.min(62, Math.ceil(w / 28)));
    const rows = 22;
    const worldSpanX = Math.max(2100, w * 2.15);
    const stepX = worldSpanX / (cols - 1);
    const depthStep = 46;
    const scrollZ = (t * 88) % depthStep;
    const fov = Math.max(520, w * 0.42) * (1 + exitFrac * 0.24);
    const camY = 178;
    const tiltX = 0.22;
    const cosX = Math.cos(tiltX), sinX = Math.sin(tiltX);
    const yawSway = Math.sin(t * 0.28) * 0.04;
    const cosY = Math.cos(yawSway), sinY = Math.sin(yawSway);

    const floorPts = [];
    const ceilPts = [];
    for (let r = 0; r < rows; r++) {
      const fRow = [];
      const cRow = [];
      const rowNorm = r / (rows - 1); // 0 = far horizon, 1 = near foreground
      const vzWorld = (rows - 1 - r) * depthStep + 135 - scrollZ;
      const worldPhaseZ = vzWorld + Math.floor((t * 88) / depthStep) * depthStep;
      const pulseZ = Math.exp(-Math.pow((rowNorm - waveZ) / 0.095, 2));

      for (let c = 0; c < cols; c++) {
        const vx = (c - (cols - 1) * 0.5) * stepX;
        const centerClear = 1 - Math.exp(-Math.pow(vx / (worldSpanX * 0.19), 2)) * 0.68;
        const ridge = (
          Math.sin(vx * 0.0095 + t * 0.85) * 34
          + Math.cos(worldPhaseZ * 0.0155 - t * 0.55) * 28
          + Math.sin((vx * 0.65 - worldPhaseZ * 0.85) * 0.008) * 22
        ) * centerClear * intro;

        const vyFloor = camY - ridge;
        const rx = vx * cosY - vzWorld * sinY;
        const rz1 = vx * sinY + vzWorld * cosY;
        const ryF = vyFloor * cosX - rz1 * sinX;
        const rzF = Math.max(70, vyFloor * sinX + rz1 * cosX);
        const scF = fov / rzF;
        const sxF = cx + rx * scF;
        const syF = horizonY + ryF * scF + h * 0.04;
        const elev = Math.max(0, Math.min(1, (ridge + 60) / 128));
        const scan = Math.max(pulseZ, Math.exp(-Math.pow(((sxF / w) - scanX) / 0.075, 2)) * 0.85);
        fRow.push({ sx: sxF, sy: syF, elev, scan, rowNorm });

        // Subtle inverted high-altitude ceiling canopy (every other row needed visually, full matrix cheap)
        const vyCeil = -(camY * 1.18) + ridge * 0.58;
        const ryC = vyCeil * cosX - rz1 * sinX;
        const rzC = Math.max(70, vyCeil * sinX + rz1 * cosX);
        const scC = fov / rzC;
        cRow.push({ sx: cx + rx * scC, sy: horizonY + ryC * scC - h * 0.05 });
      }
      floorPts.push(fRow);
      ceilPts.push(cRow);
    }

    // Draw subtle upper atmospheric canopy contours (every 2nd row for lean elegance)
    ctx.lineWidth = 0.8;
    for (let r = 0; r < rows; r += 2) {
      const fade = (0.04 + (r / rows) * 0.11) * intro;
      ctx.beginPath();
      for (let c = 0; c < cols; c++) {
        const p = ceilPts[r][c];
        if (c === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
      }
      ctx.strokeStyle = isLight
        ? `rgba(0, 100, 130, ${(fade * 0.85).toFixed(3)})`
        : `rgba(24, 236, 255, ${fade.toFixed(3)})`;
      ctx.stroke();
    }

    // Draw lower topographic wireframe contours + dual-pass radar-pulse bloom
    for (let r = 0; r < rows; r++) {
      const fade = (0.07 + Math.pow(r / rows, 1.3) * 0.38) * intro;
      ctx.lineWidth = r % 3 === 0 ? 1.25 : 0.85;
      ctx.beginPath();
      for (let c = 0; c < cols; c++) {
        const p = floorPts[r][c];
        if (c === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
      }
      ctx.strokeStyle = isLight
        ? `rgba(0, 100, 130, ${(fade * 0.78).toFixed(3)})`
        : `rgba(24, 236, 255, ${(fade * 0.86).toFixed(3)})`;
      ctx.stroke();

      ctx.beginPath();
      let hasPulse = false;
      for (let c = 0; c < cols - 1; c++) {
        const p1 = floorPts[r][c], p2 = floorPts[r][c + 1];
        if (Math.max(p1.scan, p2.scan) < 0.36) continue;
        hasPulse = true;
        ctx.moveTo(p1.sx, p1.sy);
        ctx.lineTo(p2.sx, p2.sy);
      }
      if (hasPulse) {
        if (!isLight) {
          ctx.lineWidth = 4.6;
          ctx.strokeStyle = `rgba(24, 236, 255, ${(0.18 * intro).toFixed(3)})`;
          ctx.stroke();
        }
        ctx.lineWidth = 1.65;
        ctx.strokeStyle = isLight ? 'rgba(0, 100, 130, 0.72)' : 'rgba(155, 250, 255, 0.90)';
        ctx.stroke();
      }
    }

    // Cross-grid depth struts
    ctx.lineWidth = 0.8;
    ctx.strokeStyle = isLight ? 'rgba(17, 21, 29, 0.08)' : `rgba(170, 205, 255, ${(0.11 * intro).toFixed(3)})`;
    ctx.beginPath();
    for (let c = 0; c < cols; c += 2) {
      for (let r = 0; r < rows; r++) {
        const p = floorPts[r][c];
        if (r === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
      }
    }
    ctx.stroke();

    // Elevation summit glints + crosshairs when radar wavefront sweeps over peaks
    for (let r = 2; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        const p = floorPts[r][c];
        const intensity = Math.max(p.elev - 0.56, 0) * 1.45 + p.scan * 0.75;
        if (intensity < 0.36) continue;
        const a = Math.min(0.95, intensity) * intro;
        const isMag = p.elev > 0.80 && (c + r) % 3 === 0;
        ctx.fillStyle = isLight
          ? (isMag ? `rgba(154, 27, 181, ${a.toFixed(3)})` : `rgba(0, 100, 130, ${a.toFixed(3)})`)
          : (isMag ? `rgba(234, 94, 255, ${a.toFixed(3)})` : `rgba(24, 236, 255, ${a.toFixed(3)})`);
        const sz = p.scan > 0.55 ? 3.4 : 2.2;
        ctx.fillRect(p.sx - sz * 0.5, p.sy - sz * 0.5, sz, sz);
        if (p.scan > 0.65 && p.elev > 0.54) {
          ctx.fillRect(p.sx - 6, p.sy - 0.5, 12, 1);
          ctx.fillRect(p.sx - 0.5, p.sy - 6, 1, 12);
        }
      }
    }

    // LAYER 3: Central 3D Holographic Core (Gyroscopic Reticle Rings + Nested Icosahedron & Octahedron)
    const coreScale = Math.min(w, h) * 0.255 * (0.76 + 0.24 * intro + exitFrac * 0.22);
    const coreY = h * 0.49;
    const coreFov = 760;
    const coreDist = 660;
    const projectCore = (x, y, z) => {
      const s = coreFov / Math.max(120, coreDist + z);
      return { sx: cx + x * s, sy: coreY + y * s, z, s };
    };
    const rot3 = (vx, vy, vz, ax, ay, az) => {
      const cy = Math.cos(ay), sy = Math.sin(ay);
      const x1 = vx * cy - vz * sy;
      const z1 = vx * sy + vz * cy;
      const cx1 = Math.cos(ax), sx1 = Math.sin(ax);
      const y2 = vy * cx1 - z1 * sx1;
      const z2 = vy * sx1 + z1 * cx1;
      const cz = Math.cos(az), sz = Math.sin(az);
      return [x1 * cz - y2 * sz, x1 * sz + y2 * cz, z2];
    };

    // Subtle tactical axis hairlines framing the core
    ctx.save();
    ctx.strokeStyle = isLight ? 'rgba(0, 100, 130, 0.14)' : 'rgba(24, 236, 255, 0.14)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(cx - coreScale * 1.95, coreY); ctx.lineTo(cx - coreScale * 1.32, coreY);
    ctx.moveTo(cx + coreScale * 1.32, coreY); ctx.lineTo(cx + coreScale * 1.95, coreY);
    ctx.moveTo(cx, coreY - coreScale * 1.48); ctx.lineTo(cx, coreY - coreScale * 1.15);
    ctx.moveTo(cx, coreY + coreScale * 1.15); ctx.lineTo(cx, coreY + coreScale * 1.48);
    ctx.stroke();

    // 3 Gyroscopic 3D Orbital Rings
    const drawGyroRing = (rad, ax, ay, az, color, width, dash, ticks) => {
      ctx.save();
      ctx.beginPath();
      if (dash) ctx.setLineDash(dash);
      const segs = 80;
      for (let i = 0; i <= segs; i++) {
        const a = (i / segs) * Math.PI * 2;
        const [rx, ry, rz] = rot3(Math.cos(a) * rad, 0, Math.sin(a) * rad, ax, ay, az);
        const p = projectCore(rx, ry, rz);
        if (i === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
      }
      ctx.strokeStyle = color;
      ctx.lineWidth = width;
      ctx.stroke();
      ctx.setLineDash([]);
      if (ticks) {
        ctx.beginPath();
        for (let i = 0; i < 24; i++) {
          const a = (i / 24) * Math.PI * 2;
          const len = i % 6 === 0 ? 1.07 : 1.03;
          const [x1, y1, z1] = rot3(Math.cos(a) * rad, 0, Math.sin(a) * rad, ax, ay, az);
          const [x2, y2, z2] = rot3(Math.cos(a) * rad * len, 0, Math.sin(a) * rad * len, ax, ay, az);
          const p1 = projectCore(x1, y1, z1);
          const p2 = projectCore(x2, y2, z2);
          ctx.moveTo(p1.sx, p1.sy); ctx.lineTo(p2.sx, p2.sy);
        }
        ctx.strokeStyle = color;
        ctx.lineWidth = 1.1;
        ctx.stroke();
      }
      ctx.restore();
    };

    const spinBoost = exitFrac * 1.6;
    drawGyroRing(
      coreScale * 1.38,
      0.32 + Math.sin(t * 0.4) * 0.08,
      t * 0.34 + spinBoost,
      0.16,
      isLight ? 'rgba(0, 100, 130, 0.34)' : 'rgba(24, 236, 255, 0.36)',
      1.2,
      null,
      true,
    );
    drawGyroRing(
      coreScale * 1.18,
      1.04 + Math.cos(t * 0.35) * 0.12,
      -t * 0.48 - spinBoost,
      -0.42,
      isLight ? 'rgba(154, 27, 181, 0.34)' : 'rgba(234, 94, 255, 0.38)',
      1.1,
      [5, 6],
      false,
    );
    drawGyroRing(
      coreScale * 1.56,
      -0.58,
      t * 0.22 + 0.9,
      0.52,
      isLight ? 'rgba(143, 78, 0, 0.26)' : 'rgba(255, 190, 59, 0.26)',
      0.95,
      [3, 9],
      false,
    );

    // Orbiting telemetry packets racing on the inclined gyro ring
    for (let i = 0; i < 4; i++) {
      const a = t * 1.45 + i * (Math.PI * 0.5);
      const [rx, ry, rz] = rot3(
        Math.cos(a) * coreScale * 1.18,
        0,
        Math.sin(a) * coreScale * 1.18,
        1.04 + Math.cos(t * 0.35) * 0.12,
        -t * 0.48 - spinBoost,
        -0.42,
      );
      const p = projectCore(rx, ry, rz);
      ctx.fillStyle = isLight ? '#006482' : '#ffffff';
      ctx.fillRect(p.sx - 2, p.sy - 2, 4, 4);
    }

    // Outer Wireframe Geodesic Icosahedron
    const icoProj = BOOT_ICO.verts.map(([vx, vy, vz]) => {
      const [rx, ry, rz] = rot3(
        vx * coreScale * 0.88,
        vy * coreScale * 0.88,
        vz * coreScale * 0.88,
        t * 0.38 + 0.4,
        t * 0.58 + spinBoost,
        t * 0.16,
      );
      return projectCore(rx, ry, rz);
    });

    const backPath = new Path2D();
    const frontPath = new Path2D();
    BOOT_ICO.edges.forEach(([i, j]) => {
      const a = icoProj[i], b = icoProj[j];
      const target = (a.z + b.z) * 0.5 < 0 ? frontPath : backPath;
      target.moveTo(a.sx, a.sy);
      target.lineTo(b.sx, b.sy);
    });
    ctx.strokeStyle = isLight ? 'rgba(0, 100, 130, 0.18)' : 'rgba(24, 236, 255, 0.16)';
    ctx.lineWidth = 0.9;
    ctx.stroke(backPath);
    if (!isLight) {
      ctx.strokeStyle = 'rgba(24, 236, 255, 0.18)';
      ctx.lineWidth = 4.2;
      ctx.stroke(frontPath);
    }
    ctx.strokeStyle = isLight ? 'rgba(0, 100, 130, 0.62)' : 'rgba(24, 236, 255, 0.72)';
    ctx.lineWidth = 1.35;
    ctx.stroke(frontPath);

    // Icosahedron vertex diamonds
    icoProj.forEach((p) => {
      const front = p.z < 0;
      const r = front ? 3.2 : 1.9;
      ctx.fillStyle = isLight
        ? (front ? 'rgba(0, 100, 130, 0.85)' : 'rgba(0, 100, 130, 0.30)')
        : (front ? 'rgba(180, 252, 255, 0.92)' : 'rgba(24, 236, 255, 0.30)');
      ctx.fillRect(p.sx - r * 0.5, p.sy - r * 0.5, r, r);
    });

    // Counter-Rotating Inner Octahedron Core
    const octProj = BOOT_ICO.octVerts.map(([vx, vy, vz]) => {
      const [rx, ry, rz] = rot3(
        vx * coreScale * 0.46,
        vy * coreScale * 0.46,
        vz * coreScale * 0.46,
        -t * 0.62,
        -t * 0.86 - spinBoost,
        t * 0.32,
      );
      return projectCore(rx, ry, rz);
    });
    ctx.beginPath();
    BOOT_ICO.octEdges.forEach(([i, j]) => {
      ctx.moveTo(octProj[i].sx, octProj[i].sy);
      ctx.lineTo(octProj[j].sx, octProj[j].sy);
    });
    if (!isLight) {
      ctx.strokeStyle = 'rgba(234, 94, 255, 0.18)';
      ctx.lineWidth = 3.8;
      ctx.stroke();
    }
    ctx.strokeStyle = isLight ? 'rgba(154, 27, 181, 0.52)' : 'rgba(234, 94, 255, 0.68)';
    ctx.lineWidth = 1.2;
    ctx.stroke();

    // 3D Orbital Constellation Dust (hard-edged tactical squares)
    BOOT_ICO.dust.forEach((d) => {
      const ang = d.a + t * d.spd;
      const rad = coreScale * d.r;
      const p = projectCore(Math.cos(ang) * rad, d.y * coreScale, Math.sin(ang) * rad);
      const sz = p.z < 0 ? 2.4 : 1.5;
      ctx.fillStyle = isLight
        ? (d.accent ? 'rgba(154, 27, 181, 0.45)' : 'rgba(0, 100, 130, 0.34)')
        : (d.accent ? 'rgba(234, 94, 255, 0.62)' : 'rgba(24, 236, 255, 0.46)');
      ctx.fillRect(p.sx - sz * 0.5, p.sy - sz * 0.5, sz, sz);
    });
    ctx.restore();
  }

  let lastFrame = 0;
  let lastHeroFrame = -Infinity;
  let lastWallTick = Date.now();
  let animRafId = 0;
  let windowFocused = typeof document.hasFocus === 'function' ? document.hasFocus() : true;

  function shouldRunAnimLoop() {
    if (document.hidden) return false;
    if (bootSplash.active) return true;
    return windowFocused;
  }

  function ensureAnimLoop() {
    if (!animRafId && shouldRunAnimLoop()) {
      lastFrame = 0;
      animRafId = requestAnimationFrame(tickAnimations);
    }
  }

  // Re-attach WebKit/WebView2/WebKitGTK GPU canvas & CALayer backing stores after sleep/wake
  // or heavy system GPU load eviction (prevents blank dark window with orphaned CSS laser layer).
  function recoverCompositorSurfaces() {
    if (document.hidden) return;
    document.body.style.transform = 'translateZ(0)';
    requestAnimationFrame(() => {
      document.body.style.transform = '';
      ['hero-wave', 'causal-3d'].forEach((id) => {
        const c = $(id);
        if (c && c.width > 0 && c.height > 0) {
          c.width = c.width;
        }
      });
      lastHeroFrame = -Infinity;
      drawHero3DTerrain();
      if (state.view === 'graph' && (state.graph3dMode || state.graphAllMode)) {
        draw3DConstellation(0);
      }
      if (bootSplash.active) {
        bootSplash.drawnStatic = false;
        drawBootSplash3D(performance.now());
      }
    });
  }

  function setWindowActiveState(active, { recover = false } = {}) {
    windowFocused = Boolean(active);
    document.body.classList.toggle('window-inactive', !windowFocused || document.hidden);
    if (shouldRunAnimLoop()) {
      if (recover) recoverCompositorSurfaces();
      ensureAnimLoop();
    } else if (animRafId) {
      cancelAnimationFrame(animRafId);
      animRafId = 0;
    }
  }

  function tickAnimations(now) {
    animRafId = 0;
    const wallNow = Date.now();
    const wallGap = wallNow - lastWallTick;
    lastWallTick = wallNow;
    if (wallGap > 15000 && !document.hidden) {
      recoverCompositorSurfaces();
    }
    if (!shouldRunAnimLoop()) return;
    // Real elapsed time, so motion runs at the same speed on 60 Hz and 120 Hz displays
    const dt = lastFrame ? Math.min(0.05, (now - lastFrame) / 1000) : 0;
    lastFrame = now;
    const motion = reduceMotion.matches ? 0 : dt;
    state.time += motion;
    if (bootSplash.active) {
      drawBootSplash3D(now);
    }
    if (setupOpen() && state.setup.step === 'choose') {
      drawSetupChoiceCanvases();
    }
    // Ambient hero canvas at 30fps (paused while splash is opaque or window is unfocused!)
    if ((!bootSplash.active || bootSplash.exiting) && now - lastHeroFrame >= 32) {
      lastHeroFrame = now;
      drawHero3DTerrain();
    }
    if (!bootSplash.active && state.view === 'graph' && (state.graph3dMode || state.graphAllMode)) {
      draw3DConstellation(motion);
    }
    animRafId = requestAnimationFrame(tickAnimations);
  }

  // ---- VIEW SWITCHER WITH LASER SCAN-WIPE ----
  function switchView(viewName, opts = {}) {
    const sameView = state.view === viewName;
    closeActiveDropdown();
    state.view = viewName;
    const meta = VIEW_META[viewName];
    $('hero-heading').textContent = meta.title;
    $('hero-subtitle').textContent = meta.sub;

    if (!sameView) {
      const wipe = $('scan-wipe');
      wipe.classList.remove('firing');
      void wipe.offsetWidth;
      wipe.classList.add('firing');

      document.querySelectorAll('.view').forEach((v) => v.classList.remove('active'));
      $('view-' + viewName).classList.add('active');
    }
    document.querySelectorAll('.nav-tab').forEach((t) => {
      const on = t.dataset.view === viewName;
      t.classList.toggle('active', on);
      if (on) t.setAttribute('aria-current', 'page'); else t.removeAttribute('aria-current');
    });

    if (viewName === 'chronicle') {
      if (state._feedStale && state._feedStale[state.feedMode]) {
        state._feedStale[state.feedMode] = false;
        loadFeed({ live: true, animate: false });
      }
    } else if (viewName === 'graph') {
      if (opts.load === false) return;
      if (!state.graph) {
        const ep = state.feedMode === 'dreams' ? state.selectedDream : state.selectedEpisode;
        loadGraph(ep && ep.link_count > 0 ? ep.id : null);
      } else if (!state.graph3dMode) {
        renderCausalGraph2D();
      }
    } else if (viewName === 'memory') {
      const ov = state.overview;
      const needCore = !state.coreSections.length && (!ov || ov.core_sections > 0);
      const needFacts = !state.facts.length && (!ov || ov.facts_total > 0);
      if (opts.load !== false && (needCore || needFacts || state._memoryStale)) {
        state._memoryStale = false;
        loadMemoryAndFacts({ live: true, animate: false }).catch(reportFault('MEMORY LOAD FAILED'));
      } else {
        renderCoreTabs();
        renderCoreSections();
        renderFacts();
      }
    } else if (viewName === 'dreaming') {
      renderDreaming();
    } else if (viewName === 'ops') {
      renderOps();
    } else if (viewName === 'settings') {
      if (state.settingsSection === 'watcher' && !state.embedderCatalog && !state.embedderLoading) {
        loadEmbedderCatalog();
      }
      renderSettingsPanel();
      renderSettingsDiff();
    }
  }

  // ---- OVERVIEW + 30-DAY SPARKLINE ----
  async function loadOverview() {
    const settle = (cmd) => invoke(cmd).then((v) => ({ v }), (err) => ({ err }));
    const [ovR, opsR, buildR, cfgR, rigorR, sleepR, idR, idxR] = await Promise.all([
      'get_overview', 'get_ops_snapshot', 'get_build_label', 'get_config_redacted', 'get_rigor_snapshot', 'get_sleep_state', 'get_agent_identities', 'get_index_progress',
    ].map(settle));

    if (buildR.v) {
      state.buildInfo = buildR.v;
      $('footer-build-top').textContent = buildR.v.title || 'KIROKU';
      $('footer-build-sub').textContent = buildR.v.detail || '';
      $('footer-build-sub').classList.toggle('hidden', !buildR.v.detail);
    }
    // Never replace state.configDraft when config is unchanged — replacing the object reference
    // behind already-rendered 04 DREAMING / 06 SETTINGS controls would orphan their closures and
    // make the first dropdown/toggle interaction silently mutate a detached copy!
    if (cfgR.v && !computeConfigDiffs().length) {
      const prevSha = state.configOriginal && state.configOriginal.config_sha256;
      const prevPath = state.configOriginal && state.configOriginal.config_path;
      const unchanged = Boolean(
        state.configOriginal
        && state.configDraft
        && prevSha === cfgR.v.config_sha256
        && prevPath === cfgR.v.config_path
        && JSON.stringify(state.configOriginal) === JSON.stringify(cfgR.v)
      );
      if (!unchanged) {
        state.configOriginal = cfgR.v;
        const fresh = JSON.parse(JSON.stringify(cfgR.v));
        if (state.configDraft) {
          Object.keys(state.configDraft).forEach((k) => {
            if (!(k in fresh)) delete state.configDraft[k];
          });
          Object.assign(state.configDraft, fresh);
        } else {
          state.configDraft = fresh;
        }
        state._configDiskChanged = true;
        if (prevSha !== cfgR.v.config_sha256 || prevPath !== cfgR.v.config_path) {
          renderConfigPath(cfgR.v);
        }
      }
    }
    if (idxR.v) {
      state.indexProgress = idxR.v;
      renderIndexProgress();
      syncIndexPoller();
    }
    if (ovR.err) throw ovR.err;

    const prevOv = state.overview;
    const ov = ovR.v;
    state.overview = ov;
    if (opsR.v) state.ops = opsR.v;
    if (rigorR.v) state.rigorSnap = rigorR.v;
    if (sleepR.v) state.sleepState = sleepR.v;
    if (idR.v) {
      state.agentIdentities = {};
      idR.v.forEach((it) => { state.agentIdentities[(it.agent_id || '').toLowerCase()] = it; });
    }
    const partial = [opsR, cfgR, rigorR, idR].find((r) => r.err);
    if (partial) reportFault('PARTIAL SNAPSHOT')(partial.err);

    animateCounter($('kpi-episodes'), ov.episodes);
    animateCounter($('kpi-chapters'), ov.chapters);
    animateCounter($('kpi-facts'), ov.facts_active);
    animateCounter($('kpi-raw'), ov.raw_turns);
    animateCounter($('kpi-links'), ov.causal_links);
    animateCounter($('kpi-core'), ov.core_sections);

    // Compact secondary telemetry on KPI tiles (never repeats the giant count or says "Click to view")
    const days30 = (state.ops && state.ops.activity_30d) || [];
    const last7 = days30.slice(-7).reduce((acc, d) => acc + Number(d.total || 0), 0);
    const retiredFacts = Math.max(0, Number(ov.facts_total || 0) - Number(ov.facts_active || 0));
    const pendingSess = Number((state.ops && state.ops.pending_sessions_hint) || 0);
    const kEp = $('kpi-btn-episodes');
    if (kEp) kEp.title = `+${fmtNum(last7)} in last 7d`;
    const kCh = $('kpi-btn-chapters');
    if (kCh) kCh.title = ov.chapters ? `${(ov.episodes / ov.chapters).toFixed(1)} episodes / chapter` : '';
    const kFa = $('kpi-btn-facts');
    if (kFa) kFa.title = `${fmtNum(retiredFacts)} retired · ${fmtNum(ov.facts_total)} total`;
    const kRw = $('kpi-btn-raw');
    if (kRw) kRw.title = pendingSess ? `${fmtNum(pendingSess)} settled sessions awaiting review` : 'All settled sessions reviewed';
    const kLn = $('kpi-btn-links');
    if (kLn) kLn.title = ov.episodes ? `${(ov.causal_links / ov.episodes).toFixed(2)} links / episode` : '';
    const kCo = $('kpi-btn-core');
    if (kCo) kCo.title = `${ov.lineages.length} lineages`;

    // Reflect real verification status & O(1) integrity health bar in the twin hero HUD card.
    syncHeroChainBadge();
    const ramMb = (state.ops && state.ops.rss_mb > 0) ? state.ops.rss_mb : ov.rss_mb;
    const rssEl = $('footer-rss');
    rssEl.textContent = `RAM ${Number(ramMb || 0).toFixed(1)} MB`;
    const embLoaded = state.ops ? state.ops.embedder_loaded : null;
    rssEl.title = embLoaded === true
      ? 'Daemon RSS · ONNX embedder loaded'
      : (embLoaded === false ? 'Daemon RSS · ONNX embedder unloaded (idle)' : 'Daemon RSS footprint');

    const online = !!(state.ops && state.ops.daemon_socket_present);
    $('footer-daemon').textContent = online ? 'ONLINE' : 'OFFLINE';
    $('footer-dot').classList.toggle('offline', !online);
    $('footer-pid').textContent = online && state.ops.daemon_pid ? `PID ${state.ops.daemon_pid}` : 'STANDALONE';

    renderLineageBars(ov.lineages);
    renderHatchBar(ov.lineages);
    renderSparkline((state.ops && state.ops.activity_30d) || []);
    const trayPop = $('tray-popover');
    if (trayPop && !trayPop.classList.contains('hidden')) renderTrayPopover();
    return prevOv;
  }

  // Re-read everything the user can currently see; background live events reconcile surgically with zero flicker.
  let refreshInFlight = false;
  let refreshQueuedMode = null; // null | 'background' | 'foreground'
  let lastLiveWatermark = '';
  function computeLiveWatermark(ov, ops) {
    const headsSig = ((ops && ops.integrity_heads) || [])
      .map((h) => `${h.scope}:${h.head_seq}:${h.head_hash}`)
      .sort()
      .join('|');
    return [
      headsSig,
      ov ? ov.episodes : 0,
      ov ? ov.chapters : 0,
      ov ? ov.facts_active : 0,
      ov ? ov.facts_total : 0,
      ov ? ov.raw_turns : 0,
      ov ? ov.causal_links : 0,
      ov ? ov.core_sections : 0,
      ov ? ov.rigor_tagged_count : 0,
      ov ? ov.latest_occurred_at : '',
    ].join('#');
  }

  async function refreshAll({ background = false } = {}) {
    const btn = $('refresh-btn');
    if (refreshInFlight) {
      // Foreground always upgrades a queued background refresh so manual Refresh / post-mutation reloads are never dropped
      if (!background) refreshQueuedMode = 'foreground';
      else if (refreshQueuedMode !== 'foreground') refreshQueuedMode = 'background';
      return;
    }
    refreshInFlight = true;
    if (!background && btn) {
      btn.disabled = true;
      btn.classList.add('busy');
    }
    try {
      const prevOv = await loadOverview();
      const ov = state.overview;
      const nextWatermark = computeLiveWatermark(ov, state.ops);
      const anyDataChanged = !prevOv || nextWatermark !== lastLiveWatermark;
      lastLiveWatermark = nextWatermark;
      $('fault-panel').classList.add('hidden');
      if (!background) {
        mountWizardControls();
        mountStatusFilterSelect();
        state.hubs = [];
        state.coreSections = [];
        state.facts = [];
        state.pinnedFact = null;
        state._memoryStale = false;
        state._feedStale = { episodes: false, chapters: false, raw: false };
        readerForceGen += 1;
        const center = state.graph && state.graph.center_id;
        state.graph = null;
        const jobs = [loadFeed({ live: false })];
        if (state.view === 'graph') jobs.push(loadGraph(center || null));
        if (state.view === 'memory') jobs.push(loadMemoryAndFacts({ live: false }));
        if (state.view === 'ops') renderOps({ live: false });
        if (state.view === 'dreaming') renderDreaming();
        if (state.view === 'settings') { renderSettingsPanel(); renderSettingsDiff(); }
        await Promise.all(jobs);
      } else {
        // Surgical live reconciliation: always refetch the visible pane when any sealed write/watermark moves
        // (so in-place amends, core updates, and edge edits are never missed), and let keyed renderers no-op unchanged rows!
        if (!state._feedStale || typeof state._feedStale !== 'object') {
          state._feedStale = { episodes: false, dreams: false, chapters: false, raw: false };
        }
        const jobs = [];
        if (anyDataChanged) {
          if (state.view === 'chronicle') {
            jobs.push(loadFeed({ live: true, animate: true }));
            ['episodes', 'dreams', 'chapters', 'raw'].forEach((m) => {
              if (m !== state.feedMode) state._feedStale[m] = true;
            });
          } else {
            state._feedStale = { episodes: true, dreams: true, chapters: true, raw: true };
          }
          if (state.view === 'memory') {
            jobs.push(loadMemoryAndFacts({ live: true, animate: true }));
          } else {
            state._memoryStale = true;
          }
          const graphChanged = !prevOv
            || anyDataChanged
            || prevOv.episodes !== ov.episodes
            || prevOv.chapters !== ov.chapters
            || prevOv.causal_links !== ov.causal_links;
          if (graphChanged) {
            if (state.view === 'graph') {
              const center = state.graph && state.graph.center_id;
              state.hubs = [];
              jobs.push(loadGraph(center || null, undefined, { live: true }));
            } else {
              state.hubs = [];
              state.graph = null;
            }
          }
        }
        if (state.view === 'ops') renderOps({ live: true });
        // Never disrupt user focus, open portaled dropdowns, agent picker, or staged edits in Dreaming/Settings during background ticks
        const diskCfgChanged = Boolean(state._configDiskChanged);
        state._configDiskChanged = false;
        const nextRigorSig = computeDreamRigorSig();
        const rigorChanged = state._lastDreamRigorSig !== undefined && nextRigorSig !== state._lastDreamRigorSig;
        if (state.view === 'dreaming' && (diskCfgChanged || rigorChanged) && !computeConfigDiffs().length) {
          const active = document.activeElement;
          const busyDream = Boolean(
            activeDropdownCloser
            || state.agentPickerOpen
            || (active && $('view-dreaming').contains(active) && active !== $('view-dreaming'))
          );
          if (!busyDream) renderDreaming();
        }
        if (state.view === 'settings' && diskCfgChanged && !computeConfigDiffs().length) {
          const active = document.activeElement;
          const busySettings = Boolean(
            activeDropdownCloser
            || (active && $('view-settings').contains(active) && active !== $('view-settings'))
          );
          if (!busySettings) { renderSettingsPanel(); renderSettingsDiff(); }
        }
        await Promise.all(jobs);
      }
      syncSystemBadge();
      maybeAutoVerifyChain();
    } catch (err) {
      if (state.overview) {
        if (!background) reportFault('REFRESH FAILED')(err);
      } else {
        const msg = errText(err);
        const daemonOutdated = /does not support `chronicle\/|upgrade\/restart daemon/i.test(msg);
        const daemonDown = daemonOutdated || /daemon|socket|connect|offline|rpc|chronicle\//i.test(msg);
        if (daemonDown && !state.autoStartDaemonTried && !state.userStoppedDaemon) {
          state.autoStartDaemonTried = true;
          try {
            const st = await invoke('get_setup_status').catch(() => null);
            if (st) state.setup.status = st;
            if (st && st.db_exists && st.kiroku_bin) {
              await invoke('daemon_control', { action: daemonOutdated ? 'restart' : 'start' });
              refreshInFlight = false;
              if (!background) {
                btn.disabled = false;
                btn.classList.remove('busy');
              }
              return refreshAll({ background });
            }
          } catch (_) { /* fall through to recovery panel */ }
        }
        const fTitle = $('fault-title');
        if (fTitle) fTitle.textContent = daemonOutdated ? 'DAEMON RESTART / UPGRADE REQUIRED' : (daemonDown ? 'KIROKU DAEMON OFFLINE' : 'CHRONICLE UNAVAILABLE');
        const fBtn = $('btn-fault-start-daemon');
        if (fBtn) {
          fBtn.dataset.action = daemonOutdated ? 'restart' : 'start';
          fBtn.textContent = daemonOutdated ? '↻ RESTART DAEMON' : '▶ START DAEMON';
        }
        $('fault-msg').textContent = msg;
        $('fault-panel').classList.remove('hidden');
        invoke('get_setup_status').then((st) => {
          state.setup.status = st;
          if (!bootSplash.active && !hasBlockingModal() && st && !st.db_exists && st.needs_onboarding) openSetupWizard('choose');
        }).catch(() => {});
      }
    } finally {
      refreshInFlight = false;
      if (!background && btn) {
        btn.disabled = false;
        btn.classList.remove('busy');
      }
      if (refreshQueuedMode) {
        const nextBg = refreshQueuedMode === 'background';
        refreshQueuedMode = null;
        refreshAll({ background: nextBg });
      }
    }
  }

  // The store only returns days that have episodes, so lay them onto a real 30-day calendar.
  function calendarWindow(days, span) {
    const byDate = new Map(days.map((d) => [d.date, d]));
    const iso = (dt) => `${dt.getFullYear()}-${String(dt.getMonth() + 1).padStart(2, '0')}-${String(dt.getDate()).padStart(2, '0')}`;
    const end = new Date();
    end.setHours(12, 0, 0, 0);
    const last = days.length ? days[days.length - 1].date : '';
    if (last > iso(end)) end.setTime(new Date(`${last}T12:00:00`).getTime());
    return Array.from({ length: span }, (_, i) => {
      const dt = new Date(end);
      dt.setDate(end.getDate() - (span - 1 - i));
      return byDate.get(iso(dt)) || { date: iso(dt), total: 0, by_lineage: {} };
    });
  }

  let sparkHoveredDate = null;
  let sparkSummaryText = '';
  let sparkDaysByDate = new Map();
  function renderSparkline(activity, { forceColor = false } = {}) {
    const host = $('spark-bars');
    const days = calendarWindow(activity, 30);
    const maxDay = Math.max(1, ...days.map((d) => d.total));
    const trackH = Math.round(host.clientHeight) || 42;
    sparkSummaryText = `${fmtNum(days.reduce((n, d) => n + d.total, 0))} EPISODES`;
    sparkDaysByDate = new Map(days.map((d) => [d.date, d]));

    const existing = new Map();
    [...host.children].forEach((n) => { if (n.dataset && n.dataset.date) existing.set(n.dataset.date, n); });
    const wantedDates = new Set(days.map((d) => d.date));
    existing.forEach((n, dt) => { if (!wantedDates.has(dt)) n.remove(); });

    days.forEach((d, idx) => {
      let col = existing.get(d.date);
      const entries = Object.entries(d.by_lineage || {}).sort((a, b) => b[1] - a[1]);
      const piecesSig = `${entries.map(([ag, cnt]) => `${ag}:${cnt}`).join('|')}|${state.theme}`;
      const targetH = d.total ? `${Math.max(4, Math.round((d.total / maxDay) * trackH))}px` : '2px';

      if (!col) {
        col = el('div', 'spark-col');
        col.dataset.date = d.date;
        const stack = el('div', 'spark-stack' + (d.total ? '' : ' idle'));
        stack.style.height = targetH;
        col.appendChild(stack);
        col.addEventListener('mouseenter', () => {
          sparkHoveredDate = col.dataset.date;
          const cur = sparkDaysByDate.get(sparkHoveredDate);
          if (cur) $('spark-hover').textContent = `${cur.date.slice(5)} · ${cur.total} EPISODES`;
        });
        col.addEventListener('mouseleave', () => {
          if (sparkHoveredDate === col.dataset.date) sparkHoveredDate = null;
          $('spark-hover').textContent = sparkSummaryText;
        });
        host.appendChild(col);
      }

      const stack = col.firstElementChild;
      stack.classList.toggle('idle', !d.total);
      if (stack.style.height !== targetH) stack.style.height = targetH;
      if (forceColor || stack.dataset.sig !== piecesSig) {
        stack.dataset.sig = piecesSig;
        clear(stack);
        entries.forEach(([ag, cnt]) => {
          const piece = el('div', 'spark-piece');
          piece.style.flexGrow = String(cnt);
          piece.style.background = colorFor(ag);
          stack.appendChild(piece);
        });
      }

      const curAtIdx = host.children[idx];
      if (curAtIdx !== col) host.insertBefore(col, curAtIdx || null);
    });

    if (sparkHoveredDate && sparkDaysByDate.has(sparkHoveredDate)) {
      const cur = sparkDaysByDate.get(sparkHoveredDate);
      $('spark-hover').textContent = `${cur.date.slice(5)} · ${cur.total} EPISODES`;
    } else {
      sparkHoveredDate = null;
      $('spark-hover').textContent = sparkSummaryText;
    }
  }

  let hatchHoveredAgent = null;
  let hatchLastLineages = [];
  function renderHatchReadout(lineages, hovered) {
    const out = $('hatch-readout');
    if (!out) return;
    if (!lineages || !lineages.length) {
      if (out.dataset.sig !== 'empty') {
        out.dataset.sig = 'empty';
        clear(out);
        out.appendChild(el('span', 'hatch-chip-more', 'NO EPISODES'));
      }
      return;
    }
    if (hovered) {
      const sig = `hov:${hovered.agent_id}:${hovered.episodes}:${hovered.pct}:${state.theme}`;
      if (out.dataset.sig === sig) return;
      out.dataset.sig = sig;
      clear(out);
      const wrap = el('span', 'hatch-live');
      const sw = el('span', 'hatch-sw');
      sw.style.background = colorFor(hovered.agent_id);
      wrap.append(
        sw,
        el('span', null, displayNameFor(hovered.agent_id).toUpperCase()),
        el('span', 'hatch-live-meta', `· ${fmtNum(hovered.episodes)} EP (${hovered.pct}%)`)
      );
      out.appendChild(wrap);
      return;
    }
    if (state.selectedAuthor) {
      const sel = lineages.find((x) => x.agent_id === state.selectedAuthor);
      const sig = `sel:${state.selectedAuthor}:${sel ? sel.episodes : 0}:${sel ? sel.pct : 0}:${state.theme}`;
      if (out.dataset.sig === sig) return;
      out.dataset.sig = sig;
      clear(out);
      const btn = el('button', 'hatch-live-clear');
      btn.type = 'button';
      btn.title = 'Clear lineage filter';
      const sw = el('span', 'hatch-sw');
      sw.style.background = colorFor(state.selectedAuthor);
      const detail = sel ? ` · ${fmtNum(sel.episodes)} EP (${sel.pct}%)` : '';
      btn.append(sw, el('span', null, `${displayNameFor(state.selectedAuthor).toUpperCase()}${detail} ×`));
      btn.addEventListener('click', () => setAuthorFilter(null));
      out.appendChild(btn);
      return;
    }
    const top = lineages.slice(0, 3);
    const sig = `top:${top.map((l) => `${l.agent_id}:${l.episodes}:${l.pct}`).join('|')}:${lineages.length}:${state.theme}`;
    if (out.dataset.sig === sig) return;
    out.dataset.sig = sig;
    clear(out);
    top.forEach((l) => {
      const chip = el('button', 'hatch-chip');
      chip.type = 'button';
      chip.title = `${displayNameFor(l.agent_id)} · ${fmtNum(l.episodes)} episodes (${l.pct}%)`;
      const sw = el('span', 'hatch-sw');
      sw.style.background = colorFor(l.agent_id);
      chip.append(
        sw,
        el('span', null, displayNameFor(l.agent_id).toUpperCase()),
        el('span', 'hatch-chip-pct', `${Math.round(l.pct)}%`)
      );
      chip.addEventListener('click', () => { switchView('chronicle'); toggleAuthorFilter(l.agent_id); });
      out.appendChild(chip);
    });
    if (lineages.length > 3) {
      out.appendChild(el('span', 'hatch-chip-more', `+${lineages.length - 3}`));
    }
  }

  const ENABLE_LINEAGE_SHARE_RIBBON = false;
  const HATCH_MAX_SEGS = 32;
  function renderHatchBar(lineages) {
    if (!ENABLE_LINEAGE_SHARE_RIBBON) return;
    const bar = $('lineage-hatch-bar');
    hatchLastLineages = lineages;
    const lbl = $('hatch-label');
    if (lbl) lbl.textContent = lineages.length ? `LINEAGE SHARE · ${lineages.length}` : 'LINEAGE SHARE';

    // Bucket beyond top 32 lineages into a single OTHER (+N) segment so 500+ agents never clip or create 500 tab stops
    const sorted = [...lineages].sort((a, b) => b.episodes - a.episodes);
    let displaySegs = sorted;
    if (sorted.length > HATCH_MAX_SEGS) {
      const head = sorted.slice(0, HATCH_MAX_SEGS - 1);
      const tail = sorted.slice(HATCH_MAX_SEGS - 1);
      if (state.selectedAuthor && !head.some((x) => x.agent_id === state.selectedAuthor)) {
        const selIdx = tail.findIndex((x) => x.agent_id === state.selectedAuthor);
        if (selIdx >= 0) {
          head.push(tail.splice(selIdx, 1)[0]);
        }
      }
      const otherEp = tail.reduce((s, x) => s + Number(x.episodes || 0), 0);
      const otherPct = Number(tail.reduce((s, x) => s + Number(x.pct || 0), 0).toFixed(1));
      displaySegs = [
        ...head,
        { agent_id: '__other__', label: `OTHER (+${tail.length})`, episodes: otherEp, pct: otherPct, isOther: true },
      ];
    }
    bar.classList.toggle('dense', displaySegs.length > 24);

    const existing = new Map();
    [...bar.children].forEach((n) => { if (n.dataset && n.dataset.agent) existing.set(n.dataset.agent, n); });
    const wanted = new Set(displaySegs.map((l) => l.agent_id));
    existing.forEach((n, aid) => { if (!wanted.has(aid)) n.remove(); });

    displaySegs.forEach((l, idx) => {
      let seg = existing.get(l.agent_id);
      const col = l.isOther ? 'var(--text-muted)' : colorFor(l.agent_id);
      if (!seg) {
        seg = el('button', 'hatch-seg');
        seg.type = 'button';
        seg.dataset.agent = l.agent_id;
        seg.addEventListener('mouseenter', () => {
          hatchHoveredAgent = l.agent_id;
          const cur = l.isOther ? l : hatchLastLineages.find((x) => x.agent_id === l.agent_id);
          renderHatchReadout(hatchLastLineages, cur ? { ...cur, agent_id: cur.label || cur.agent_id } : null);
        });
        seg.addEventListener('focus', () => {
          hatchHoveredAgent = l.agent_id;
          const cur = l.isOther ? l : hatchLastLineages.find((x) => x.agent_id === l.agent_id);
          renderHatchReadout(hatchLastLineages, cur ? { ...cur, agent_id: cur.label || cur.agent_id } : null);
        });
        seg.addEventListener('mouseleave', () => {
          if (hatchHoveredAgent === l.agent_id) hatchHoveredAgent = null;
          renderHatchReadout(hatchLastLineages, null);
        });
        seg.addEventListener('blur', () => {
          if (hatchHoveredAgent === l.agent_id) hatchHoveredAgent = null;
          renderHatchReadout(hatchLastLineages, null);
        });
        seg.addEventListener('click', () => {
          if (l.isOther) {
            switchView('chronicle');
            const bars = $('lineage-bars');
            if (bars) bars.scrollTop = bars.scrollHeight;
          } else {
            switchView('chronicle');
            toggleAuthorFilter(l.agent_id);
          }
        });
        bar.appendChild(seg);
      }
      seg.classList.toggle('selected', !l.isOther && state.selectedAuthor === l.agent_id);
      seg.style.flexGrow = String(Math.max(0.4, l.pct));
      seg.style.background = col;
      seg.style.color = col;
      seg.style.opacity = state.selectedAuthor && state.selectedAuthor !== l.agent_id ? '0.22' : '0.92';
      const titleName = l.label || l.agent_id;
      seg.setAttribute('aria-label', `${titleName}: ${l.episodes} episodes (${l.pct}%)`);
      const curAtIdx = bar.children[idx];
      if (curAtIdx !== seg) bar.insertBefore(seg, curAtIdx || null);
    });

    const hoveredObj = hatchHoveredAgent
      ? (displaySegs.find((x) => x.agent_id === hatchHoveredAgent) || null)
      : null;
    if (!hoveredObj) hatchHoveredAgent = null;
    renderHatchReadout(lineages, hoveredObj ? { ...hoveredObj, agent_id: hoveredObj.label || hoveredObj.agent_id } : null);
  }

  function renderLineageBars(lineages, { forceAvatar = false } = {}) {
    const host = $('lineage-bars');
    if (!lineages.length) {
      clear(host);
      host.appendChild(el('div', 'empty-state', 'No lineages recorded yet.'));
      return;
    }

    const emptyEl = host.querySelector('.empty-state');
    if (emptyEl) emptyEl.remove();

    const ordered = [...lineages].sort((a, b) => b.episodes - a.episodes);

    const existing = new Map();
    [...host.children].forEach((n) => { if (n.dataset && n.dataset.agent) existing.set(n.dataset.agent, n); });
    const wanted = new Set(ordered.map((l) => l.agent_id));
    existing.forEach((n, aid) => { if (!wanted.has(aid)) n.remove(); });

    ordered.forEach((l, idx) => {
      const col = colorFor(l.agent_id);
      const isSelected = state.selectedAuthor === l.agent_id;
      const avSig = avatarSigFor(l.agent_id);
      let row = existing.get(l.agent_id);

      if (!row) {
        row = el('div', 'lbar-row' + (isSelected ? ' selected' : ''));
        row.dataset.agent = l.agent_id;
        row.dataset.avSig = avSig;
        row.style.setProperty('--fam-color', col);
        const label = displayNameFor(l.agent_id);
        const identWrap = el('span', 'lbar-ident');
        identWrap.appendChild(makeAgentAvatar(l.agent_id, { size: 18 }));
        const name = el('span', 'lbar-name', label);
        name.style.color = col;
        identWrap.appendChild(name);
        const countEl = el('span', 'lbar-count');
        row.append(identWrap, countEl);
        row.title = label.toLowerCase() !== l.agent_id.toLowerCase()
          ? `${label} (${l.agent_id}): ${l.episodes} episodes (${l.pct}%)`
          : `${label}: ${l.episodes} episodes (${l.pct}%)`;
        actionable(row, () => toggleAuthorFilter(l.agent_id), `Filter by ${label}, ${l.episodes} episodes`);
        row.setAttribute('aria-pressed', String(isSelected));
        const curAtIdx = host.children[idx];
        host.insertBefore(row, curAtIdx || null);
        animateCounter(countEl, l.episodes);
      } else {
        const curAtIdx = host.children[idx];
        if (curAtIdx !== row) {
          const hadFocus = document.activeElement === row;
          host.insertBefore(row, curAtIdx || null);
          if (hadFocus) row.focus({ preventScroll: true });
        }
        const label = displayNameFor(l.agent_id);
        row.style.setProperty('--fam-color', col);
        row.classList.toggle('selected', isSelected);
        row.setAttribute('aria-pressed', String(isSelected));
        row.setAttribute('aria-label', `Filter by ${label}, ${l.episodes} episodes`);
        row.title = label.toLowerCase() !== l.agent_id.toLowerCase()
          ? `${label} (${l.agent_id}): ${l.episodes} episodes (${l.pct}%)`
          : `${label}: ${l.episodes} episodes (${l.pct}%)`;
        if (forceAvatar || row.dataset.avSig !== avSig) {
          row.dataset.avSig = avSig;
          const identWrap = row.querySelector('.lbar-ident');
          if (identWrap && identWrap.firstElementChild) {
            identWrap.replaceChild(makeAgentAvatar(l.agent_id, { size: 18 }), identWrap.firstElementChild);
          }
        }
        const nameEl = row.querySelector('.lbar-name');
        if (nameEl) {
          if (nameEl.textContent !== label) nameEl.textContent = label;
          nameEl.style.color = col;
        }
        const countEl = row.querySelector('.lbar-count');
        if (countEl) animateCounter(countEl, l.episodes);
      }
    });
  }

  function setAuthorFilter(agentId) {
    state.selectedAuthor = agentId;
    const btn = $('filter-status');
    btn.textContent = agentId ? `FILTER: ${displayNameFor(agentId).toUpperCase()} ×` : '';
    btn.classList.toggle('hidden', !agentId);
    state.pinnedItem = null;
    if (state.overview) {
      const bars = $('lineage-bars');
      const focused = document.activeElement && document.activeElement.closest('.lbar-row');
      const scroll = bars.scrollTop;
      renderLineageBars(state.overview.lineages);
      renderHatchBar(state.overview.lineages);
      bars.scrollTop = scroll;
      const again = focused && [...bars.children].find((n) => n.dataset.agent === focused.dataset.agent);
      if (again) again.focus({ preventScroll: true });
    }
    return loadFeed();
  }
  const toggleAuthorFilter = (agentId) => setAuthorFilter(state.selectedAuthor === agentId ? null : agentId);

  // ---- EPISODES, CHAPTERS & RAW TRANSCRIPTS FEED ----
  const EPISODE_LIMIT = 150;
  const CHAPTER_LIMIT = 100;
  const RAW_LIMIT = 120;
  const LIVE_MAX_KEEP = 1000;
  let feedSeq = 0;
  async function loadFeed({ append = false, live = false, animate = live } = {}) {
    const seq = append ? feedSeq : ++feedSeq; // a slow earlier load must not overwrite a newer one
    const mode = state.feedMode;
    const pageSize = mode === 'raw' ? RAW_LIMIT : mode === 'chapters' ? CHAPTER_LIMIT : EPISODE_LIMIT;
    const currentLen = mode === 'raw'
      ? state.rawTurns.length
      : mode === 'chapters'
        ? state.chapters.length
        : mode === 'dreams'
          ? state.dreams.length
          : state.episodes.length;
    const offset = append ? currentLen : 0;
    // Preserve loaded LOAD MORE pages during live refreshes instead of truncating back to page 1
    const reqLimit = append ? pageSize : (live && currentLen > pageSize ? Math.min(LIVE_MAX_KEEP, currentLen) : pageSize);
    if (append) {
      if (state.feedLoadingMore) return;
      state.feedLoadingMore = true;
      renderFeed();
    }
    try {
      let rows;
      if (mode === 'raw') {
        rows = await invoke('list_raw_turns', { query: null, limit: reqLimit, offset });
      } else if (mode === 'chapters') {
        rows = (await invoke('list_chapters', { author: state.selectedAuthor, limit: reqLimit, offset }))
          .map((ch) => ({ ...ch, isChapter: true }));
      } else {
        rows = await invoke('list_episodes', {
          query: null,
          author: state.selectedAuthor,
          category: null,
          epistemicStatus: state.selectedEpistemicStatus !== 'all' ? state.selectedEpistemicStatus : null,
          dreamOnly: mode === 'dreams',
          limit: reqLimit,
          offset,
        });
      }
      if (seq !== feedSeq) {
        if (append) state.feedLoadingMore = false;
        return;
      }
      state.feedHasMore[mode] = rows.length >= reqLimit;
      if (mode === 'raw') state.rawTurns = append ? [...state.rawTurns, ...rows] : rows;
      else if (mode === 'chapters') state.chapters = append ? [...state.chapters, ...rows] : rows;
      else if (mode === 'dreams') state.dreams = append ? [...state.dreams, ...rows] : rows;
      else state.episodes = append ? [...state.episodes, ...rows] : rows;
      state.feedLoadingMore = false;
      if (state._feedStale && typeof state._feedStale === 'object') state._feedStale[mode] = false;
      renderFeed({ animateNew: Boolean(animate) && !append, live });
    } catch (err) {
      state.feedLoadingMore = false;
      if (seq === feedSeq) {
        if (append) renderFeed();
        if (!live) reportFault('FEED LOAD FAILED')(err);
      }
    }
  }

  // list_raw_turns takes no author argument, so the lineage filter applies to the fetched turns.
  const fetchedRows = () => (state.feedMode === 'raw'
    ? state.rawTurns.filter((rt) => !state.selectedAuthor || rt.author_agent === state.selectedAuthor)
    : state.feedMode === 'chapters'
      ? state.chapters
      : state.feedMode === 'dreams'
        ? state.dreams
        : state.episodes);

  // The feed holds loaded pages. An item opened from search that falls outside them is
  // pinned on top, so selection, j/k and re-renders treat it like any other row.
  function visibleRows() {
    const rows = fetchedRows();
    const pin = state.pinnedItem;
    if (!pin || pin.mode !== state.feedMode || rows.some((r) => r.id === pin.item.id)) return rows;
    return [pin.item, ...rows];
  }

  let feedRenderContextKey = '';
  function feedItemSig(r, mode) {
    const pinMark = state.pinnedItem && state.pinnedItem.item === r ? '1' : '0';
    const av = avatarSigFor(mode === 'raw' && r.role === 'user' ? 'user' : r.author_agent);
    if (mode === 'raw') {
      return `raw:${r.id}:${r.step_index}:${r.char_count}:${r.occurred_at}:${r.thread_title}:${fnv1a36(r.snippet)}:${r.workspace || ''}:${r.model_name || ''}:${pinMark}:${av}:${state.theme}`;
    }
    if (mode === 'chapters') {
      return `ch:${r.id}:${r.title}:${fnv1a36(r.summary)}:${r.start_date}:${r.end_date}:${r.level}:${pinMark}:${av}:${state.theme}`;
    }
    return `ep:${r.id}:${r.title}:${r.occurred_at}:${r.category}:${r.significance}:${r.pinned ? 1 : 0}:${r.link_count || 0}:${r.visibility || 'group'}:${r.discreet ? 1 : 0}:${r.dream_kind || ''}:${r.epistemic_status || ''}:${r.investigation_status || ''}:${pinMark}:${av}:${state.theme}`;
  }

  function renderFeed({ animateNew = false, forceRebuild = false, live = false } = {}) {
    const mode = state.feedMode;
    const raw = mode === 'raw';
    const isChapters = mode === 'chapters';
    const isDreams = mode === 'dreams';
    const rows = visibleRows();
    const fetched = raw ? state.rawTurns.length : fetchedRows().length;
    const hasMore = Boolean(state.feedHasMore[mode]);
    const noun = raw ? 'turns' : isChapters ? 'chapters' : isDreams ? 'dreams' : 'episodes';
    $('ep-status-filter').classList.toggle('hidden', raw || isChapters || !(state.overview && state.overview.rigor_tagged_count > 0));

    const list = $('episode-list');
    const ctxKey = `${mode}|${state.selectedAuthor || ''}|${state.selectedEpistemicStatus || 'all'}`;
    const sameContext = !forceRebuild && ctxKey === feedRenderContextKey;
    feedRenderContextKey = ctxKey;

    if (!rows.length) {
      clear(list);
      const filtered = state.selectedAuthor || (!raw && !isChapters && state.selectedEpistemicStatus !== 'all');
      const msg = isDreams && state.selectedEpistemicStatus === 'all'
        ? `No dream or sleep consolidation episodes recorded${state.selectedAuthor ? ` for ${displayNameFor(state.selectedAuthor).toUpperCase()}` : ''} yet.`
        : filtered ? `No ${noun} match the current filters.` : `No ${noun} recorded yet.`;
      list.appendChild(el('div', 'empty-state', msg));
      showReaderEmpty();
      return;
    }

    const existingRows = new Map();
    let existingLoadMore = null;
    let prevTopId = null;
    if (sameContext) {
      [...list.children].forEach((n) => {
        if (n.classList.contains('ep-row') && n.dataset.id) {
          if (!prevTopId) prevTopId = n.dataset.id;
          existingRows.set(n.dataset.id, n);
        } else if (n.classList.contains('load-more-wrap')) {
          existingLoadMore = n;
        } else {
          n.remove();
        }
      });
    } else {
      clear(list);
    }

    const wasScrolledDown = sameContext && list.scrollTop > 4;
    const prevSelected = raw
      ? state.selectedRaw
      : isChapters
        ? state.selectedChapter
        : isDreams
          ? state.selectedDream
          : state.selectedEpisode;
    const anchorId = prevSelected && existingRows.has(prevSelected.id) ? prevSelected.id : null;
    const anchorRectTopBefore = anchorId && wasScrolledDown ? existingRows.get(anchorId).getBoundingClientRect().top : 0;

    const wantedIds = new Set(rows.map((r) => r.id));
    existingRows.forEach((n, id) => { if (!wantedIds.has(id)) n.remove(); });

    // Gate arrival slide-in strictly to rows arriving ABOVE the previous head (never tail backfill on archive/retire!)
    const prevTopNewIdx = prevTopId ? rows.findIndex((r) => r.id === prevTopId) : -1;
    const newInserted = [];
    rows.forEach((r, idx) => {
      const sig = feedItemSig(r, mode);
      let rowEl = existingRows.get(r.id);
      const isHeadArrival = sameContext && animateNew && existingRows.size > 0 && !rowEl
        && (prevTopNewIdx === -1 || idx < prevTopNewIdx);

      if (!rowEl || rowEl.dataset.sig !== sig) {
        const hadFocus = Boolean(rowEl && document.activeElement === rowEl);
        const fresh = raw ? makeRawRow(r) : r.isChapter ? makeChapterRow(r) : makeEpisodeRow(r);
        fresh.dataset.sig = sig;
        if (rowEl && rowEl.parentNode === list) list.replaceChild(fresh, rowEl);
        rowEl = fresh;
        if (hadFocus) rowEl.focus({ preventScroll: true });
        if (isHeadArrival && !reduceMotion.matches) {
          rowEl.classList.add('ep-row-enter', 'ep-row-fresh');
          newInserted.push(rowEl);
        }
      }

      const curAtIdx = list.children[idx];
      if (curAtIdx !== rowEl) list.insertBefore(rowEl, curAtIdx || null);
    });

    // Reconcile Load More button in place so keyboard focus & scroll position are preserved across live events
    if (hasMore) {
      const lblText = state.feedLoadingMore
        ? 'LOADING MORE…'
        : `LOAD MORE ${noun.toUpperCase()} · ${fmtNum(fetched)} LOADED`;
      if (existingLoadMore) {
        const btn = existingLoadMore.querySelector('.load-more-btn');
        if (btn) {
          if (btn.textContent !== lblText) btn.textContent = lblText;
          btn.disabled = state.feedLoadingMore;
        }
        if (list.lastElementChild !== existingLoadMore) list.appendChild(existingLoadMore);
      } else {
        const wrap = el('div', 'load-more-wrap');
        const btn = el('button', 'load-more-btn', lblText);
        btn.type = 'button';
        btn.disabled = state.feedLoadingMore;
        btn.addEventListener('click', () => loadFeed({ append: true }));
        wrap.appendChild(btn);
        list.appendChild(wrap);
      }
    } else if (existingLoadMore) {
      existingLoadMore.remove();
    }

    if (anchorId && wasScrolledDown) {
      const anchorEl = [...list.children].find((n) => n.dataset && n.dataset.id === anchorId);
      if (anchorEl) {
        // Measure viewport-relative shift so native CSS scroll-anchoring (Chromium) doesn't double-adjust while WKWebView anchors cleanly.
        const delta = anchorEl.getBoundingClientRect().top - anchorRectTopBefore;
        if (Math.abs(delta) > 0.5) list.scrollTop += delta;
      }
    } else if (!sameContext) {
      list.scrollTop = 0;
    }

    if (newInserted.length) {
      // Remove .ep-row-enter as soon as the 320ms slide-in ends so :hover transform isn't blocked; fade .ep-row-fresh cleanly over 1.2s
      setTimeout(() => newInserted.forEach((n) => n.classList.remove('ep-row-enter')), 360);
      setTimeout(() => newInserted.forEach((n) => n.classList.remove('ep-row-fresh')), 1450);
    }

    const foundSelected = prevSelected ? rows.find((r) => r.id === prevSelected.id) : null;
    if (foundSelected) {
      selectRow(foundSelected);
    } else if (live && sameContext && prevSelected) {
      // Preserve the user's open reader instead of hijacking it to rows[0] if the open item fell past the fetched page
      [...list.children].forEach((n) => {
        if (!n.classList.contains('ep-row')) return;
        n.classList.remove('active');
        n.tabIndex = -1;
      });
      syncReaderActions();
    } else {
      selectRow(rows[0]);
    }
  }

  function makeFeedRow(item, avatar, title, metaNodes, rightNodes, preview) {
    const row = el('div', 'ep-row');
    row.dataset.id = item.id;
    row.style.borderLeftColor = colorFor(item.author_agent);
    const mid = el('div');
    const titleEl = el('div', 'ep-title', title);
    titleEl.title = title;
    const meta = el('div', 'ep-meta');
    meta.append(...metaNodes);
    mid.appendChild(titleEl);
    if (preview) mid.appendChild(el('div', 'ep-preview', preview));
    mid.appendChild(meta);
    const right = el('div', 'ep-right');
    right.append(...rightNodes);
    if (state.pinnedItem && state.pinnedItem.item === item) right.prepend(el('span', 'link-pill', 'SEARCH'));
    row.append(avatar, mid, right);
    return actionable(row, () => selectRow(item));
  }

  const cleanWorkspace = (ws) => (!ws || /^unknown$/i.test(String(ws).trim()) ? '' : String(ws).trim());

  function makeRawRow(rt) {
    const human = rt.role === 'user';
    const preview = (rt.snippet || '').replace(/\s+/g, ' ').trim();
    return makeFeedRow(
      rt,
      makeAgentAvatar(human ? 'user' : rt.author_agent, { size: 34 }),
      rt.thread_title || rt.conversation_id,
      [
        el('span', 'ep-hash', `#${rt.step_index}`),
        stampEl(rt.occurred_at, 'minute', ''),
        ...(human ? [el('span', 'user-tag', 'USER')] : []),
        ...[cleanWorkspace(rt.workspace), rt.model_name || rt.author_agent].filter(Boolean).map((t) => el('span', '', t)),
      ],
      rt.char_count ? [el('span', 'tag-chip', `${fmtNum(rt.char_count)} ch`)] : [],
      preview
    );
  }

  const chapterSpan = (ch) => (ch.start_date && ch.end_date && ch.start_date !== ch.end_date
    ? `${ch.start_date} → ${ch.end_date}`
    : ch.start_date || ch.end_date || '—');

  function makeChapterRow(ch) {
    const preview = (ch.summary || '').replace(/\s+/g, ' ').trim().slice(0, 140);
    return makeFeedRow(
      ch,
      makeAgentAvatar(ch.author_agent, { size: 34 }),
      ch.title,
      [el('span', '', chapterSpan(ch)), el('span', 'ep-cat-tag', `${ch.level || 'daily'} chapter`.trim())],
      [],
      preview
    );
  }

  function isPrivateItem(item) {
    if (!item) return false;
    const vis = String(item.visibility || item.peer_visibility || '').trim().toLowerCase();
    if (vis === 'private') return true;
    if (item.scope != null) {
      const sc = String(item.scope).trim().toLowerCase();
      if (sc && sc !== 'group' && sc !== 'user') return true;
    }
    return false;
  }

  function isDiscreetItem(item) {
    return Boolean(item && (item.discreet || item.peer_discreet));
  }

  // Only private/discreet items carry visibility pills — normal shared group items stay clean.
  function privacyBadges(item, { compact = false } = {}) {
    const out = [];
    if (!item) return out;
    const clsSuffix = compact ? ' compact' : '';
    if (isPrivateItem(item)) {
      const p = el('span', `vis-pill vis-private${clsSuffix}`, 'PRIVATE');
      p.title = 'Private — visible only to its authoring lineage';
      out.push(p);
    }
    if (isDiscreetItem(item)) {
      const d = el('span', `vis-pill vis-discreet${clsSuffix}`, 'DISCREET');
      d.title = 'Discreet — veiled from sibling boot cards';
      out.push(d);
    }
    return out;
  }

  // Only dream / dream-lab items carry dream badges — ordinary episodes stay uncluttered.
  function dreamBadges(item, { compact = false } = {}) {
    if (!item) return [];
    const dk = String(item.dream_kind || item.peer_dream_kind || '').trim().toLowerCase();
    if (!dk) return [];
    const clsSuffix = compact ? ' compact' : '';
    if (dk === 'dream_lab') {
      const p = el('span', `dream-pill dream-lab${clsSuffix}`, '✦ DREAM LAB');
      p.title = 'Dream Lab — autonomous dream-time exploration & research pass';
      return [p];
    }
    if (dk === 'dream') {
      const p = el('span', `dream-pill dream-sleep${clsSuffix}`, '☾ DREAM');
      p.title = 'Dream — sleep consolidation & memory reflection pass';
      return [p];
    }
    return [];
  }

  function makeEpisodeRow(ep) {
    const right = [];
    if (ep.link_count > 0) right.push(el('span', 'link-pill', `◈ ${ep.link_count}`));
    if (ep.pinned) right.push(el('span', 'pin-pill', 'PIN'));
    return makeFeedRow(
      ep,
      makeAgentAvatar(ep.author_agent, { size: 34 }),
      ep.title,
      [
        stampEl(ep.occurred_at, 'minute', ''),
        el('span', 'ep-cat-tag', ep.category),
        el('span', 'ep-hash', `#${ep.id.slice(-6)}`),
        ...dreamBadges(ep, { compact: true }),
        ...privacyBadges(ep, { compact: true }),
        ...rigorBadges(ep, { compact: true }),
      ],
      right
    );
  }

  // `active` is the default investigation state, so it carries no information as a badge.
  function rigorBadges(item, { compact = false } = {}) {
    const out = [];
    if (!item) return out;
    const hasEvidenceRef = Boolean(item.evidence_ref && String(item.evidence_ref).trim());
    if (item.epistemic_status) {
      out.push(makeEpistemicBadge(item.epistemic_status, false, {
        compact,
        hasEvidenceRef,
        evidenceBasis: item.evidence_basis || null,
      }));
    }
    if (item.investigation_status && item.investigation_status !== 'active') {
      out.push(makeEpistemicBadge(item.investigation_status, true, { compact }));
    }
    return out;
  }

  // ---- READER ----
  // Fingerprinted by full item content + avatar + theme: live refreshes leave the open reader, scroll, and text selection untouched unless its data actually changed.
  let readerKey = '';
  let readerForceGen = 0;
  function readerFingerprint(item, raw) {
    const av = avatarSigFor(raw && item.role === 'user' ? 'user' : item.author_agent);
    if (raw) {
      return `raw:${item.id}:${item.char_count}:${item.occurred_at}:${fnv1a36(item.snippet)}:${state.rawViewMode}:${av}:${state.theme}:${readerForceGen}`;
    }
    if (item.isChapter) {
      return `ch:${item.id}:${fnv1a36(item.title)}:${fnv1a36(item.summary)}:${item.start_date}:${item.end_date}:${item.level || ''}:${av}:${state.theme}:${readerForceGen}`;
    }
    return `ep:${item.id}:${fnv1a36(item.title)}:${fnv1a36(item.narrative)}:${item.occurred_at || ''}:${item.category || ''}:${item.significance || ''}:${item.mood || ''}:${(item.tags || []).join(',')}:${(item.projects || []).join(',')}:${(item.people || []).join(',')}:${item.pinned ? 1 : 0}:${item.link_count || 0}:${item.visibility || 'group'}:${item.discreet ? 1 : 0}:${item.dream_kind || ''}:${item.epistemic_status || ''}:${item.investigation_status || ''}:${fnv1a36(item.evidence_ref || '')}:${fnv1a36(item.rival_refutation || '')}:${fnv1a36(item.reconsider_if || '')}:${av}:${state.theme}:${readerForceGen}`;
  }
  function selectRow(item) {
    const mode = state.feedMode;
    const raw = mode === 'raw';
    if (raw) state.selectedRaw = item;
    else if (mode === 'chapters') state.selectedChapter = item;
    else if (mode === 'dreams') state.selectedDream = item;
    else state.selectedEpisode = item;
    [...$('episode-list').children].forEach((n) => {
      if (!n.classList.contains('ep-row')) return;
      const on = n.dataset.id === item.id;
      n.classList.toggle('active', on);
      n.tabIndex = on ? 0 : -1;
    });
    const itemKey = `${raw ? 'raw' : item.isChapter ? 'ch' : 'ep'}:${item.id}`;
    const key = readerFingerprint(item, raw);
    if (key === readerKey) { syncReaderActions(); return; }
    const body = $('reader-body');
    const keepScroll = readerKey.startsWith(`${itemKey}:`) ? body.scrollTop : 0;
    readerKey = key;
    $('reader-kicker-title').textContent = raw
      ? 'RAW TRANSCRIPT TURN'
      : item.isChapter
        ? 'CHAPTER READER'
        : item.dream_kind === 'dream_lab'
          ? 'DREAM LAB READER'
          : item.dream_kind === 'dream'
            ? 'DREAM READER'
            : 'EPISODE READER';
    clear(body);
    if (raw) renderRawTurn(body, item);
    else if (item.isChapter) renderChapter(body, item);
    else renderEpisode(body, item);
    body.scrollTop = keepScroll;
    syncReaderActions();
  }

  function showReaderEmpty() {
    readerKey = '';
    if (state.feedMode === 'raw') state.selectedRaw = null;
    else if (state.feedMode === 'chapters') state.selectedChapter = null;
    else if (state.feedMode === 'dreams') state.selectedDream = null;
    else state.selectedEpisode = null;
    const body = $('reader-body');
    clear(body);
    body.appendChild(el('div', 'empty-state', 'Nothing selected.'));
    syncReaderActions();
  }

  const readerItem = () => (state.feedMode === 'raw'
    ? state.selectedRaw
    : state.feedMode === 'chapters'
      ? state.selectedChapter
      : state.feedMode === 'dreams'
        ? state.selectedDream
        : state.selectedEpisode);

  function syncReaderActions() {
    const raw = state.feedMode === 'raw';
    const item = readerItem();
    $('btn-copy-id').disabled = !item;
    $('btn-open-graph').classList.toggle('hidden', raw || !!(item && item.isChapter));
    $('btn-open-graph').disabled = !item || !(item.link_count > 0);
    $('btn-open-graph').title = $('btn-open-graph').disabled ? 'No causal links' : 'Causal graph · G';
  }

  function openSelectedInGraph() {
    const ep = state.feedMode === 'raw' || state.feedMode === 'chapters'
      ? null
      : (state.feedMode === 'dreams' ? state.selectedDream : state.selectedEpisode);
    if (!ep || ep.isChapter) return;
    if (!(ep.link_count > 0)) { showToast('THIS EPISODE HAS NO CAUSAL LINKS'); return; }
    switchView('graph', { load: false });
    loadGraph(ep.id, true);
  }

  function makeMetaGrid(cells) {
    const grid = el('div', 'reader-meta-grid');
    cells.forEach(([k, v, opts]) => {
      const cellOpts = opts || {};
      const box = el('div', cellOpts.cls ? `reader-meta-cell ${cellOpts.cls}` : 'reader-meta-cell');
      let valEl;
      if (v instanceof Node) {
        valEl = v;
      } else if (cellOpts.copyable && v) {
        valEl = el('span', 'meta-v meta-id-val', v);
        valEl.title = `${v} — click to copy`;
        actionable(valEl, () => copyText(v, v), `Copy ${k}`);
      } else {
        valEl = appendBreakable(el('span', 'meta-v'), v || '—');
      }
      box.append(el('span', 'meta-k', k), valEl);
      grid.appendChild(box);
    });
    return grid;
  }

  function makeLineageChip(agentId, height = 30) {
    const label = displayNameFor(agentId);
    const chip = el('span', 'lineage-chip', label);
    if (label && label.toLowerCase() !== String(agentId || '').toLowerCase()) {
      chip.title = `${label} (${agentId})`;
    }
    chip.style.background = colorFor(agentId);
    chip.style.height = `${height}px`;
    chip.style.fontSize = `${Math.max(10.5, Math.round(height * 0.44))}px`;
    chip.style.padding = `0 ${Math.max(8, Math.round(height * 0.36))}px`;
    return chip;
  }

  function parseDelegatedEnvelope(text) {
    const m = /^Delegated task\s+(\S+)\s+\(([^)\n]+)\)\s+in child thread\s+(\S+)\s+\[([^\]\n]+)\]:?\s*\n?([\s\S]*)$/i.exec(text.trimStart());
    if (!m) return null;
    return { taskId: m[1], title: m[2].trim(), threadId: m[3], status: m[4].trim(), body: m[5] || '' };
  }

  function renderRawContentInto(host, fullText) {
    clear(host);
    const text = String(fullText || '');
    if (state.rawViewMode === 'raw') {
      host.appendChild(el('pre', 'raw-verbatim', text));
      return;
    }

    // 1. Pure JSON payload -> pretty-printed JSON block
    const trimmed = text.trim();
    if ((trimmed.startsWith('{') && trimmed.endsWith('}')) || (trimmed.startsWith('[') && trimmed.endsWith(']'))) {
      try {
        const parsed = JSON.parse(trimmed);
        const wrap = el('div', 'reader-md');
        const codeWrap = el('div', 'md-code-wrap');
        codeWrap.append(el('div', 'md-code-lang', 'JSON · PRETTIFIED'), el('pre', '', JSON.stringify(parsed, null, 2)));
        wrap.appendChild(codeWrap);
        host.appendChild(wrap);
        return;
      } catch (_) {}
    }

    // 2. Delegated task envelope -> crisp header card + Markdown body
    const env = parseDelegatedEnvelope(text);
    if (env) {
      const banner = el('div', 'raw-envelope-banner');
      const top = el('div', 'raw-envelope-top');
      top.append(
        el('span', 'mono-strong', `DELEGATED TASK · ${env.title}`),
        el('span', env.status.toLowerCase() === 'completed' ? 'wired-pill' : 'pin-pill', env.status.toUpperCase())
      );
      banner.appendChild(top);
      host.appendChild(banner);
      if (env.body.trim()) host.appendChild(renderSafeMarkdown(env.body));
      return;
    }

    // 3. Standard Markdown / prose transcript
    host.appendChild(renderSafeMarkdown(text));
  }

  function renderRawTurn(body, rt) {
    const header = el('div', 'reader-header');
    const kicker = el('div', 'reader-kicker');
    kicker.append(
      makeAgentAvatar(rt.role === 'user' ? 'user' : rt.author_agent, { size: 28, cornerBadge: true }),
      makeLineageChip(rt.role === 'user' ? 'user' : rt.author_agent, 28),
      ...(rt.role === 'user' ? [el('span', 'mono-dim', `→ ${displayNameFor(rt.author_agent).toUpperCase()}`)] : []),
      el('span', 'dot-sep', '·'), stampEl(rt.occurred_at)
    );
    header.append(kicker, el('h2', 'reader-title', rt.thread_title || 'Untitled Thread'), makeMetaGrid([
      ['CONVERSATION', rt.conversation_id],
      ['WORKSPACE / KIND', [cleanWorkspace(rt.workspace), rt.thread_kind].filter(Boolean).join(' · ')],
      ['MODEL / STEP', `${rt.model_name || '—'} · #${rt.step_index}`],
    ]));

    const toolbar = el('div', 'raw-toolbar');
    const charMeta = el('span', 'mono-dim', rt.char_count ? `${fmtNum(rt.char_count)} chars` : '');
    const controls = el('div', 'reader-actions');
    const seg = el('div', 'seg-toggle');
    const btnFmt = el('button', 'seg-btn' + (state.rawViewMode === 'formatted' ? ' active' : ''), 'FORMATTED');
    const btnRaw = el('button', 'seg-btn' + (state.rawViewMode === 'raw' ? ' active' : ''), 'RAW');
    btnFmt.type = 'button'; btnRaw.type = 'button';
    seg.append(btnFmt, btnRaw);
    const btnCopy = el('button', 'mini-btn', 'COPY TEXT');
    btnCopy.type = 'button';
    controls.append(seg, btnCopy);
    toolbar.append(charMeta, controls);

    const contentHost = el('div');
    const RAW_CACHE_MAX = 50;
    const getCachedRaw = (id) => {
      if (!state.rawContentCache.has(id)) return null;
      const val = state.rawContentCache.get(id);
      state.rawContentCache.delete(id);
      state.rawContentCache.set(id, val);
      return val;
    };
    const setCachedRaw = (id, val) => {
      state.rawContentCache.delete(id);
      state.rawContentCache.set(id, val);
      while (state.rawContentCache.size > RAW_CACHE_MAX) {
        const oldest = state.rawContentCache.keys().next().value;
        state.rawContentCache.delete(oldest);
      }
    };
    let resolvedText = getCachedRaw(rt.id);
    const setMode = (mode) => {
      state.rawViewMode = mode;
      btnFmt.classList.toggle('active', mode === 'formatted');
      btnRaw.classList.toggle('active', mode === 'raw');
      renderRawContentInto(contentHost, resolvedText !== null ? resolvedText : rt.snippet);
    };
    btnFmt.addEventListener('click', () => setMode('formatted'));
    btnRaw.addEventListener('click', () => setMode('raw'));
    btnCopy.addEventListener('click', () => copyText(resolvedText !== null ? resolvedText : rt.snippet, 'TURN TEXT'));

    body.append(header, toolbar, contentHost);

    if (resolvedText !== null) {
      renderRawContentInto(contentHost, resolvedText);
      return;
    }

    renderRawContentInto(contentHost, rt.snippet);
    const loadingNote = el('div', 'mono-dim raw-loading', 'Loading full turn…');
    contentHost.appendChild(loadingNote);

    const targetId = rt.id;
    invoke('get_raw_turn_content', { id: targetId }).then((full) => {
      setCachedRaw(targetId, full);
      if (state.feedMode !== 'raw' || !state.selectedRaw || state.selectedRaw.id !== targetId) return;
      resolvedText = full;
      charMeta.textContent = `${fmtNum([...full].length)} chars`;
      renderRawContentInto(contentHost, full);
    }).catch((err) => { loadingNote.textContent = `Full turn unavailable, preview shown: ${errText(err)}`; });
  }

  function renderEpisode(body, ep) {
    const header = el('div', 'reader-header');
    const kicker = el('div', 'reader-kicker');
    const sigVal = String(ep.significance || '').toUpperCase();
    const sigEl = el('span', sigVal === 'CRITICAL' || sigVal === 'HIGH' ? 'mono-bright' : 'mono-dim', `SIGNIFICANCE: ${sigVal || 'MEDIUM'}`);
    kicker.append(
      makeAgentAvatar(ep.author_agent, { size: 30, cornerBadge: true }),
      makeLineageChip(ep.author_agent, 30),
      el('span', 'mono-bright', ep.category.toUpperCase()), el('span', 'dot-sep', '·'),
      sigEl,
      ...dreamBadges(ep),
      ...privacyBadges(ep),
      ...rigorBadges(ep)
    );
    const metaCells = [
      ['EPISODE ID', ep.id, { cls: 'cell-id', copyable: true }],
      ['OCCURRED AT', stampEl(ep.occurred_at, 'full', 'meta-v'), { cls: 'cell-tight' }],
    ];
    if (ep.mood && String(ep.mood).trim()) {
      metaCells.push(['MOOD', el('span', 'meta-v meta-mood-val', String(ep.mood).trim()), { cls: 'cell-tight' }]);
    }
    header.append(kicker, el('h2', 'reader-title', ep.title), makeMetaGrid(metaCells));

    if (ep.tags.length || ep.projects.length || ep.people.length) {
      const chips = el('div', 'chip-row');
      ep.projects.forEach((p) => { const c = el('span', 'tag-chip', `proj:${p}`); c.style.borderColor = colorFor(ep.author_agent); chips.appendChild(c); });
      ep.tags.forEach((t) => chips.appendChild(el('span', 'tag-chip', `#${t}`)));
      ep.people.forEach((p) => chips.appendChild(el('span', 'tag-chip', `@${p}`)));
      header.appendChild(chips);
    }

    const evidenceHost = el('div', 'hidden');
    header.appendChild(evidenceHost);
    const linksHost = el('div', 'reader-links-footer hidden');
    body.append(header, renderSafeMarkdown(ep.narrative), linksHost);

    // Hydrate evidence metadata, genealogy edges, parent chapters, causal links, and epistemic transitions
    invoke('get_item_evidence', { itemType: 'episode', itemId: ep.id }).then((details) => {
      if (evidenceHost.isConnected) renderReaderEvidencePanel(evidenceHost, ep, details);
      if (linksHost.isConnected) renderReaderLinksFooter(linksHost, 'episode', details);
    }).catch(reportFault('EVIDENCE LOAD FAILED'));
  }

  function renderChapter(body, ch) {
    const header = el('div', 'reader-header');
    const kicker = el('div', 'reader-kicker');
    kicker.append(
      makeAgentAvatar(ch.author_agent, { size: 30, cornerBadge: true }),
      makeLineageChip(ch.author_agent, 30), el('span', 'mono-bright', `${ch.level || ''} chapter`.trim().toUpperCase())
    );
    header.append(kicker, el('h2', 'reader-title', ch.title), makeMetaGrid([
      ['CHAPTER ID', ch.id, { cls: 'cell-id', copyable: true }],
      ['SPAN', el('span', 'meta-v', chapterSpan(ch)), { cls: 'cell-tight' }],
      ['WRITTEN', stampEl(ch.created_at, 'full', 'meta-v'), { cls: 'cell-tight' }],
    ]));
    if (ch.tags.length) {
      const chips = el('div', 'chip-row');
      ch.tags.forEach((t) => chips.appendChild(el('span', 'tag-chip', `#${t}`)));
      header.appendChild(chips);
    }
    const linksHost = el('div', 'reader-links-footer hidden');
    body.append(header, renderSafeMarkdown(ch.summary), linksHost);

    invoke('get_item_evidence', { itemType: 'chapter', itemId: ch.id }).then((details) => {
      if (linksHost.isConnected) renderReaderLinksFooter(linksHost, 'chapter', details);
    }).catch(reportFault('CHAPTER LINKS LOAD FAILED'));
  }

  function formatCausalRel(edge) {
    const rel = String(edge.rel_type || '').toLowerCase();
    const inc = edge.direction === 'incoming';
    if (rel === 'caused_by') {
      return inc
        ? { label: 'EFFECT', cls: 'effect', arrow: '←' }
        : { label: 'CAUSED_BY', cls: 'caused-by', arrow: '→' };
    }
    if (rel === 'linked_to') {
      return inc
        ? { label: 'LINKED_FROM', cls: 'linked', arrow: '←' }
        : { label: 'LINKED_TO', cls: 'linked', arrow: '→' };
    }
    return {
      label: rel ? rel.toUpperCase() : 'LINK',
      cls: '',
      arrow: inc ? '←' : '→',
    };
  }

  function renderReaderLinksFooter(host, itemType, details) {
    const chapters = itemType === 'episode' && Array.isArray(details && details.linked_chapters)
      ? details.linked_chapters
      : [];
    const sources = itemType === 'chapter' && Array.isArray(details && details.source_episodes)
      ? details.source_episodes
      : [];
    const sourceAnchors = Array.isArray(details && details.source_refs)
      ? details.source_refs
      : [];
    const causalEdges = ((details && details.edges) || []).filter((e) => !EVIDENCE_REL_TYPES.has(e.rel_type));

    clear(host);
    if (!chapters.length && !sources.length && !sourceAnchors.length && !causalEdges.length) {
      host.classList.add('hidden');
      return;
    }
    host.classList.remove('hidden');

    if (chapters.length) {
      const sec = el('section', 'reader-links-sec');
      const head = el('div', 'reader-links-head');
      head.append(el('span', 'pane-title', 'PART OF CHAPTERS'), el('span', 'reader-links-count', String(chapters.length)));
      sec.appendChild(head);
      const list = el('div', 'reader-links-list');
      chapters.forEach((ch) => {
        const row = el('button', 'reader-chapter-row');
        row.type = 'button';
        const levelTxt = String(ch.level || 'daily').toUpperCase();
        const titleEl = el('span', 'reader-chapter-title', ch.title);
        const spanEl = el('span', 'reader-chapter-span', chapterSpan(ch));
        row.append(el('span', 'reader-chapter-lvl', levelTxt), titleEl, spanEl);
        row.title = `Open chapter: ${ch.title}`;
        row.addEventListener('click', () => openSpotHit({
          kind: 'chapter',
          id: ch.id,
          title: ch.title,
          author_agent: ch.author_agent || '',
          date: ch.end_date || ch.start_date || '',
          occurred_at: ch.end_date || ch.start_date || '',
          excerpt: '',
        }));
        list.appendChild(row);
      });
      sec.appendChild(list);
      host.appendChild(sec);
    }

    if (sources.length) {
      const sec = el('section', 'reader-links-sec');
      const head = el('div', 'reader-links-head');
      head.append(el('span', 'pane-title', 'SOURCE EPISODES'), el('span', 'reader-links-count', String(sources.length)));
      sec.appendChild(head);
      const list = el('div', 'reader-links-list');
      sources.forEach((ep) => {
        const card = el('button', 'reader-link-card');
        card.type = 'button';
        const meta = el('div', 'reader-link-meta');
        if (ep.category) meta.appendChild(el('span', 'reader-link-cat', String(ep.category).toUpperCase()));
        if (ep.author_agent) {
          const auth = el('span', 'reader-link-agent');
          auth.appendChild(makeAgentAvatar(ep.author_agent, { size: 16, cornerBadge: false }));
          const nm = el('span', '', displayNameFor(ep.author_agent));
          nm.style.color = colorFor(ep.author_agent);
          auth.appendChild(nm);
          meta.appendChild(auth);
        }
        if (ep.occurred_at || ep.local_date) {
          meta.appendChild(stampEl(ep.occurred_at || ep.local_date, 'minute', 'reader-link-ts'));
        }
        meta.append(...dreamBadges(ep, { compact: true }), ...privacyBadges(ep, { compact: true }));
        const titleEl = el('div', 'reader-link-title', ep.title || ep.id);
        card.append(meta, titleEl);
        card.title = `Open episode: ${ep.title || ep.id}`;
        card.addEventListener('click', () => openSpotHit({
          kind: 'episode',
          id: ep.id,
          title: ep.title || ep.id,
          author_agent: ep.author_agent || '',
          date: ep.local_date || '',
          occurred_at: ep.occurred_at || ep.local_date || '',
          excerpt: '',
        }));
        list.appendChild(card);
      });
      sec.appendChild(list);
      host.appendChild(sec);
    }

    if (sourceAnchors.length) {
      const sec = el('section', 'reader-links-sec');
      const head = el('div', 'reader-links-head');
      const label = itemType === 'chapter' ? 'INHERITED TRANSCRIPT ANCHORS' : 'SOURCE TRANSCRIPT ANCHORS';
      head.append(el('span', 'pane-title', label), el('span', 'reader-links-count', String(sourceAnchors.length)));
      sec.appendChild(head);
      const list = el('div', 'reader-links-list');
      sourceAnchors.forEach((ref) => {
        const clickable = Boolean(ref.first_raw_id);
        const row = el(clickable ? 'button' : 'div', `reader-anchor-row${clickable ? '' : ' is-static'}`);
        if (clickable) row.type = 'button';
        const st = String(ref.status || 'verified');
        const stCls = st === 'verified'
          ? 'st-verified'
          : st === 'partial_or_purged'
            ? 'st-purged'
            : st === 'unsealed_source'
              ? 'st-unsealed'
              : 'st-mismatch';
        const stTxt = st === 'verified'
          ? 'VERIFIED'
          : st === 'partial_or_purged'
            ? 'PURGED'
            : st === 'unsealed_source'
              ? 'UNSEALED'
              : 'MISMATCH';
        const badge = el('span', `anchor-pill ${stCls}`, stTxt);
        const titleEl = el('span', 'reader-chapter-title', ref.thread_title || ref.conversation_id);
        const stepTxt = ref.start_step === ref.end_step
          ? `STEP ${ref.start_step}`
          : `STEPS ${ref.start_step}–${ref.end_step} (${ref.found_count}/${ref.expected_count})`;
        const spanEl = el('span', 'reader-chapter-span', stepTxt);
        row.append(badge, titleEl, spanEl);
        row.title = `${ref.conversation_id} · ${stepTxt} · ${stTxt} · ${String(ref.span_digest || '').slice(0, 16)}`;
        if (clickable) {
          const occ = ref.first_occurred_at || '';
          row.addEventListener('click', () => openSpotHit({
            kind: 'raw',
            id: ref.first_raw_id,
            title: ref.thread_title || ref.conversation_id,
            author_agent: ref.first_author_agent || '',
            date: occ ? occ.slice(0, 10) : '',
            occurred_at: occ,
            meta: ref.first_workspace || '',
            model_name: ref.first_model_name || '',
            thread_kind: ref.first_thread_kind || '',
            excerpt: '',
          }));
        }
        list.appendChild(row);
      });
      sec.appendChild(list);
      host.appendChild(sec);
    }

    if (causalEdges.length) {
      const sec = el('section', 'reader-links-sec');
      const head = el('div', 'reader-links-head');
      head.append(el('span', 'pane-title', 'CAUSAL & RELATED LINKS'), el('span', 'reader-links-count', String(causalEdges.length)));
      sec.appendChild(head);
      const list = el('div', 'reader-links-list');
      causalEdges.forEach((edge) => {
        const card = el('button', 'reader-link-card');
        card.type = 'button';
        const rel = formatCausalRel(edge);
        const meta = el('div', 'reader-link-meta');
        meta.appendChild(el('span', `reader-link-rel${rel.cls ? ` ${rel.cls}` : ''}`, `${rel.arrow} ${rel.label}`));
        if (edge.peer_author_agent) {
          const auth = el('span', 'reader-link-agent');
          auth.appendChild(makeAgentAvatar(edge.peer_author_agent, { size: 16, cornerBadge: false }));
          const nm = el('span', '', displayNameFor(edge.peer_author_agent));
          nm.style.color = colorFor(edge.peer_author_agent);
          auth.appendChild(nm);
          meta.appendChild(auth);
        }
        if (edge.peer_occurred_at) {
          meta.appendChild(stampEl(edge.peer_occurred_at, 'minute', 'reader-link-ts'));
        }
        meta.append(...dreamBadges(edge, { compact: true }), ...privacyBadges(edge, { compact: true }));
        if (edge.peer_kind && edge.peer_kind !== 'episode') {
          meta.appendChild(el('span', 'reader-link-kind', String(edge.peer_kind).toUpperCase()));
        }
        const titleEl = el('div', 'reader-link-title', edge.peer_title || edge.peer_id);
        card.append(meta, titleEl);
        card.title = `${rel.label}: ${edge.peer_title || edge.peer_id}`;
        card.addEventListener('click', () => {
          const k = edge.peer_kind;
          if (k === 'episode' || k === 'chapter' || k === 'fact') {
            openSpotHit({
              kind: k,
              id: edge.peer_id,
              title: edge.peer_title || edge.peer_id,
              author_agent: edge.peer_author_agent || '',
              date: (edge.peer_occurred_at || '').slice(0, 10),
              occurred_at: edge.peer_occurred_at || '',
              excerpt: '',
            });
          } else {
            switchView('graph', { load: false });
            loadGraph(edge.peer_id, true);
          }
        });
        list.appendChild(card);
      });
      sec.appendChild(list);
      host.appendChild(sec);
    }
  }

  function renderReaderEvidencePanel(host, ep, details) {
    const evEdges = (details && details.edges || []).filter((e) => EVIDENCE_REL_TYPES.has(e.rel_type));
    const transitions = (details && details.transitions) || [];
    const hasFields = Boolean(ep.evidence_ref || ep.rival_refutation || ep.reconsider_if);
    if (!hasFields && !evEdges.length && !transitions.length) {
      clear(host);
      host.classList.add('hidden');
      return;
    }

    clear(host);
    host.classList.remove('hidden');
    const panel = el('div', 'rigor-panel');
    const head = el('div', 'rigor-panel-head');
    head.appendChild(el('span', 'pane-title', 'EVIDENCE & EPISTEMIC RECORD'));
    const badges = el('div');
    badges.style.display = 'flex';
    badges.style.gap = '6px';
    badges.style.flexWrap = 'wrap';
    if (ep.evidence_basis) badges.appendChild(el('span', 'tag-chip', `basis:${ep.evidence_basis}`));
    head.appendChild(badges);
    panel.appendChild(head);

    const kvs = [
      ['EVIDENCE REF', ep.evidence_ref],
      ['RIVAL REFUTATION', ep.rival_refutation],
      ['RECONSIDER IF', ep.reconsider_if],
    ].filter(([, v]) => Boolean(v));
    if (kvs.length) {
      const kvList = el('div', 'rigor-kv-list');
      kvs.forEach(([k, v]) => {
        const row = el('div', 'rigor-kv');
        row.append(el('span', 'meta-k', k), el('span', 'rigor-kv-val', v));
        kvList.appendChild(row);
      });
      panel.appendChild(kvList);
    }

    if (evEdges.length) {
      panel.appendChild(el('span', 'meta-k', `EVIDENCE GENEALOGY (${evEdges.length})`));
      const elist = el('div', 'rigor-edge-list');
      evEdges.forEach((edge) => {
        const er = el('div', 'rigor-edge-row');
        const dirTag = el('span', 'mono-dim', edge.direction === 'outgoing' ? '→' : '←');
        const relChip = el('span', 'epi-pill', edge.rel_type);
        const col = evidenceEdgeColor(edge.rel_type);
        relChip.style.borderColor = col;
        relChip.style.color = col;
        er.append(dirTag, relChip, ...dreamBadges(edge), ...privacyBadges(edge), el('span', 'rigor-edge-title', edge.peer_title), el('span', 'mono-dim', edge.peer_kind));
        actionable(er, () => {
          switchView('graph', { load: false });
          loadGraph(edge.peer_id, true);
        });
        elist.appendChild(er);
      });
      panel.appendChild(elist);
    }

    if (transitions.length) {
      panel.appendChild(el('span', 'meta-k', `EPISTEMIC TRANSITIONS (${transitions.length})`));
      const tlist = el('div', 'rigor-trans-list');
      transitions.forEach((tr) => {
        const row = el('div', 'rigor-trans-row');
        const top = el('div', 'rigor-trans-top');
        const parts = [];
        if (tr.from_epistemic_status !== tr.to_epistemic_status) {
          parts.push(`${tr.from_epistemic_status || 'none'} → ${tr.to_epistemic_status || 'none'}`);
        }
        if (tr.from_investigation_status !== tr.to_investigation_status) {
          parts.push(`inv: ${tr.from_investigation_status || 'none'} → ${tr.to_investigation_status || 'none'}`);
        }
        const actor = el('span', 'mono-strong', `${tr.actor_agent.toUpperCase()} · ${parts.join(' | ') || 'updated'}`);
        actor.style.color = colorFor(tr.actor_agent);
        top.append(actor, stampEl(tr.transitioned_at));
        row.appendChild(top);
        if (tr.reason) row.appendChild(el('div', 'mono-dim', tr.reason));
        if (tr.evidence_ref) row.appendChild(el('div', 'mono-bright', `ref: ${tr.evidence_ref}`));
        tlist.appendChild(row);
      });
      panel.appendChild(tlist);
    }

    host.appendChild(panel);
  }

  // ---- GRAPH LOADING, 3D ORBIT INTERACTION & 2D FALLBACK ----
  const EVIDENCE_BTN = () => `▪ EVIDENCE: ${state.evidenceOverlay ? 'ON' : 'OFF'}`;
  function syncEvidenceUi() {
    const btn = $('btn-evidence-mode');
    btn.textContent = EVIDENCE_BTN();
    btn.classList.toggle('active', state.evidenceOverlay);
    btn.setAttribute('aria-pressed', String(state.evidenceOverlay));
    const legend = $('graph-ev-legend');
    clear(legend);
    const present = state.evidenceOverlay && state.graph
      ? [...EVIDENCE_REL_TYPES].filter((rel) => state.graph.edges.some((e) => e.rel_type === rel))
      : [];
    present.forEach((rel) => {
      const item = el('span', 'leg-item');
      const line = el('i', 'leg-line');
      line.style.background = evidenceEdgeColor(rel);
      item.append(line, document.createTextNode(rel));
      legend.appendChild(item);
    });
    legend.classList.toggle('hidden', !present.length);
  }

  function setGraphNotice(text) {
    $('graph-empty').textContent = text || '';
    $('graph-empty').classList.toggle('hidden', !text);
    $('graph-3d-hint').classList.toggle('hidden', !!text || !(state.graph3dMode || state.graphAllMode));
  }

  let graphSeq = 0;
  let lastGraphSig = '';
  let lastHubsSig = '';
  let graphSearchSeq = 0;
  let graphSearchTimer = null;

  function updateGraphBackBtn() {
    const btn = $('btn-graph-back');
    if (!btn) return;
    const len = state.graphHistory.length;
    btn.classList.toggle('hidden', len === 0);
    if (len > 0) btn.textContent = len > 1 ? `← BACK (${len})` : '← BACK';
  }

  function focusGraphNode(targetId, { pushHistory = true } = {}) {
    if (!targetId) return;
    const curCenter = state.graph && state.graph.center_id;
    if (pushHistory && (state.graphAllMode || (curCenter && curCenter !== targetId))) {
      const entry = { allMode: Boolean(state.graphAllMode), centerId: state.graphAllMode ? null : curCenter };
      const top = state.graphHistory[state.graphHistory.length - 1];
      if (!top || top.allMode !== entry.allMode || top.centerId !== entry.centerId) {
        state.graphHistory.push(entry);
        if (state.graphHistory.length > 24) state.graphHistory.shift();
      }
      updateGraphBackBtn();
    }
    loadGraph(targetId, true);
  }

  const HUBS_MAX_LIMIT = 200;
  let hubsLoadingMore = false;

  async function loadMoreHubs() {
    if (hubsLoadingMore || !state.hubsHasMore) return;
    const nextLimit = Math.min(HUBS_MAX_LIMIT, state.hubsLimit + 40);
    if (nextLimit <= state.hubsLimit) {
      state.hubsHasMore = false;
      renderHubList({ force: true });
      return;
    }
    hubsLoadingMore = true;
    renderHubList({ force: true });
    try {
      const hubs = await invoke('get_top_hubs', { limit: nextLimit });
      state.hubsLimit = nextLimit;
      state.hubs = hubs;
      state.hubsHasMore = hubs.length >= state.hubsLimit && state.hubsLimit < HUBS_MAX_LIMIT;
    } catch (err) {
      reportFault('HUBS LOAD FAILED')(err);
    } finally {
      hubsLoadingMore = false;
      renderHubList({ force: true });
    }
  }

  async function loadGraph(centerId, forceFocus, { live = false, reloadHubs = false } = {}) {
    const seq = ++graphSeq;
    if (forceFocus === true) state.graphAllMode = false;
    else if (forceFocus === false) state.graphAllMode = true;
    if (!state.graph) setGraphNotice('Loading graph…');
    let hubs;
    let graph;
    try {
      const fetchHubs = reloadHubs || !state.hubs.length || live;
      [hubs, graph] = await Promise.all([
        fetchHubs ? invoke('get_top_hubs', { limit: state.hubsLimit }) : state.hubs,
        state.graphAllMode
          ? invoke('get_full_graph')
          : invoke('get_causal_graph', { centerId: centerId || null, maxHops: state.graphMaxHops }),
      ]);
      if (seq !== graphSeq) return;
      state.hubs = hubs;
      state.hubsHasMore = hubs.length >= state.hubsLimit && state.hubsLimit < HUBS_MAX_LIMIT;
      if (live) state.nodeDetailCache.clear();
    } catch (err) {
      if (seq === graphSeq && !live) setGraphNotice(`Graph load failed: ${errText(err)}`);
      return;
    }

    const nextSig = `${state.graphAllMode ? 'all' : `${state.graphMaxHops}h`}|${graph.center_id || ''}|${graph.nodes.map((n) => `${n.id}:${n.hop}:${n.kind || ''}:${n.author_agent || ''}:${avatarSigFor(n.author_agent)}:${n.epistemic_status || ''}:${n.investigation_status || ''}:${fnv1a36(n.title)}`).join(',')}|${graph.edges.map((e) => `${e.src_id}>${e.target_id}:${e.rel_type}`).join(',')}`;
    if (live && state.graph && nextSig === lastGraphSig) {
      renderHubList();
      return;
    }
    lastGraphSig = nextSig;
    state.graph = graph;

    const g = state.graph;
    const prevSelectedId = live ? state.orbit.selectedId : null;
    const centerNode = g.nodes.find((n) => n.id === g.center_id);
    const keepNode = prevSelectedId ? g.nodes.find((n) => n.id === prevSelectedId) : null;
    $('btn-graph-scope').classList.toggle('active', state.graphAllMode);
    $('btn-graph-scope').setAttribute('aria-pressed', String(state.graphAllMode));
    if (typeof state._syncGraphHopUi === 'function') state._syncGraphHopUi();
    $('graph-meta').textContent = `${g.nodes.length} NODES · ${g.edges.length} EDGES`;
    $('graph-meta').title = '';

    state._coords3d = build3DNodeCoords(g);
    state._labelEase = new Map();
    if (!live) state._nodeAnim = new Map();
    state.projected3d = [];
    state.projectedLabels3d = [];
    if (!live) {
      state.orbit.hoverId = null;
      state.orbit.panX = 0;
      state.orbit.panY = 0;
      state.orbit.selectedId = state.graphAllMode ? null : g.center_id;
      state.graphTransform = { x: 0, y: 0, scale: 1 };
    } else {
      state.orbit.selectedId = keepNode ? keepNode.id : (state.graphAllMode ? null : g.center_id);
    }
    if (!state.evidenceOverlayTouched && g.has_rigor_data) state.evidenceOverlay = true;
    syncEvidenceUi();
    state._syncGraphSurface();
    setGraphNotice(g.nodes.length ? '' : 'No causal links recorded yet. Links appear here once episodes use caused_by or linked_to.');
    renderHubList();
    updateGraphBackBtn();
    if (state.graphAllMode && !state.orbit.selectedId) {
      state.graphDetailNode = null;
      $('graph-hop-badge').textContent = 'GALAXY';
      const detailHost = $('graph-node-detail');
      clear(detailHost);
      detailHost.appendChild(el('div', 'empty-state', 'Hover or click any star in the galaxy to inspect it. Scroll to zoom in, Shift-drag to pan, or double-click a star to focus its causal web.'));
    } else {
      const initialNode = keepNode || centerNode || g.nodes[0];
      if (initialNode && (!live || !state.graphDetailNode || state.graphDetailNode.id !== initialNode.id || state.graphDetailNode.title !== initialNode.title)) {
        showGraphNodeDetail(initialNode);
      }
    }
  }

  function renderHubList({ force = false } = {}) {
    const host = $('hub-list');
    const centerId = state.graphAllMode
      ? (state.orbit.selectedId || '')
      : (state.graph ? state.graph.center_id : '');
    const q = (state.graphSearchQuery || '').trim();
    const railTitle = $('graph-rail-title');
    if (railTitle) railTitle.textContent = q ? 'GRAPH MATCHES' : 'CAUSAL HUBS';

    let rows;
    if (q) {
      const ql = q.toLowerCase();
      const hubById = new Map(state.hubs.map((h) => [h.id, h]));
      const seen = new Set();
      rows = [];
      // 1. Instant local matches from loaded hubs (preserve link-degree rank)
      state.hubs.forEach((h) => {
        if (h.title.toLowerCase().includes(ql) || h.author_agent.toLowerCase().includes(ql) || h.id.toLowerCase().includes(ql)) {
          seen.add(h.id);
          rows.push(h);
        }
      });
      // 2. Live server matches across ALL episodes & chapters
      (state.graphSearchResults || []).forEach((hit) => {
        if (seen.has(hit.id)) return;
        seen.add(hit.id);
        const existingHub = hubById.get(hit.id);
        rows.push({
          id: hit.id,
          title: hit.title,
          author_agent: hit.author_agent || 'default',
          date: hit.date || (hit.occurred_at || '').slice(0, 10),
          degree: existingHub ? existingHub.degree : 0,
          kind: hit.kind,
          visibility: hit.visibility || (existingHub && existingHub.visibility) || 'group',
          discreet: Boolean(hit.discreet || (existingHub && existingHub.discreet)),
          dream_kind: hit.dream_kind || (existingHub && existingHub.dream_kind) || null,
        });
      });
    } else {
      rows = state.hubs;
    }

    const sig = `${q}|${state.graphSearchLoading ? 1 : 0}|${centerId}|${state.hubsHasMore ? 1 : 0}|${hubsLoadingMore ? 1 : 0}|${state.theme}|${rows.map((h) => `${h.id}:${h.degree}:${h.date}:${h.visibility || 'group'}:${h.discreet ? 1 : 0}:${h.dream_kind || ''}:${avatarSigFor(h.author_agent)}:${fnv1a36(h.title)}`).join('|')}`;
    if (!force && sig === lastHubsSig && host.childElementCount > 0) return;
    lastHubsSig = sig;
    const keepScroll = host.scrollTop;
    clear(host);

    if (!rows.length) {
      host.appendChild(el('div', 'empty-state', q
        ? (state.graphSearchLoading ? 'Searching graph nodes…' : `No episodes or chapters matching "${q}".`)
        : 'No linked episodes yet.'));
      return;
    }

    rows.forEach((h) => {
      const item = el('div', 'hub-item' + (centerId === h.id ? ' active' : ''));
      const top = el('div', 'hub-top');
      const authWrap = el('span', 'lbar-ident');
      authWrap.appendChild(makeAgentAvatar(h.author_agent, { size: 19 }));
      const auth = el('span', 'lbar-name', displayNameFor(h.author_agent));
      auth.style.color = colorFor(h.author_agent);
      authWrap.append(auth, ...dreamBadges(h, { compact: true }), ...privacyBadges(h, { compact: true }));
      const rightMeta = el('span', 'hub-meta-r');
      const degEl = el('span', 'hub-deg' + (h.degree > 0 ? '' : ' isolated'),
        h.degree > 0 ? `${h.degree} ${h.degree === 1 ? 'LINK' : 'LINKS'}` : '0 LINKS');
      rightMeta.append(degEl, document.createTextNode('·'), el('span', '', h.date || ''));
      top.append(authWrap, rightMeta);
      const title = el('div', 'hub-title', h.title);
      title.title = h.title;
      item.append(top, title);
      host.appendChild(actionable(item, () => focusGraphNode(h.id)));
    });

    if (!q && state.hubsHasMore) {
      const wrap = el('div', 'hub-more-wrap');
      const btn = el('button', 'mini-btn', hubsLoadingMore ? 'LOADING HUBS…' : `LOAD MORE HUBS (${state.hubs.length} SHOWN)`);
      btn.type = 'button';
      btn.disabled = hubsLoadingMore;
      btn.addEventListener('click', () => loadMoreHubs());
      wrap.appendChild(btn);
      host.appendChild(wrap);
    }
    host.scrollTop = keepScroll;
  }

  // In the full constellation Rust reuses `hop` as a connectivity tier, not a distance.
  const TIER_NAMES = ['HUB', 'LINKED', 'STANDALONE'];
  let nodeDetailSeq = 0;

  function renderGraphNodeDetailBody(n, detail) {
    const host = $('graph-node-detail');
    clear(host);
    const kind = (detail && detail.kind) || n.kind || 'episode';
    const author = (detail && detail.author_agent) || n.author_agent || 'default';
    const title = (detail && detail.title) || n.title || '';
    const date = (detail && detail.date) || n.date || '';
    const category = (detail && detail.category) || n.category || '';
    const significance = (detail && detail.significance) || '';
    const mood = (detail && detail.mood) || '';
    const rigorSrc = detail || n;

    const headRow = el('div', 'node-detail-head');
    const ident = el('div', 'node-detail-ident');
    ident.appendChild(makeAgentAvatar(author, { size: 26, cornerBadge: false }));
    ident.append(makeLineageChip(author, 24), ...dreamBadges(rigorSrc), ...privacyBadges(rigorSrc), ...rigorBadges(rigorSrc));
    if (category) ident.appendChild(el('span', 'tag-chip', category.toUpperCase()));
    if (significance && significance !== 'medium') ident.appendChild(el('span', 'tag-chip', significance.toUpperCase()));
    if (mood) ident.appendChild(el('span', 'tag-chip', mood));
    headRow.appendChild(ident);

    const titleEl = el('div', 'node-detail-title', title);
    const metaRow = el('div', 'node-detail-meta');
    if (date) metaRow.appendChild(stampEl((detail && detail.occurred_at) || date, 'date', ''));
    metaRow.appendChild(appendBreakable(el('span', 'node-detail-id'), n.id));

    host.append(headRow, titleEl, metaRow);

    if (rigorSrc.evidence_ref || rigorSrc.reconsider_if || rigorSrc.rival_refutation) {
      const box = el('div', 'fact-rigor-detail');
      if (rigorSrc.evidence_ref) box.appendChild(el('div', '', `REF: ${rigorSrc.evidence_ref}`));
      if (rigorSrc.reconsider_if) box.appendChild(el('div', '', `RECONSIDER IF: ${rigorSrc.reconsider_if}`));
      if (rigorSrc.rival_refutation) box.appendChild(el('div', '', `RIVAL: ${rigorSrc.rival_refutation}`));
      host.appendChild(box);
    }

    const bodyWrap = el('div', 'node-detail-body');
    const fullText = (detail && detail.narrative) || n.snippet || '';
    if (fullText) {
      bodyWrap.appendChild(renderSafeMarkdown(fullText));
    } else {
      bodyWrap.appendChild(el('div', 'mono-dim', 'No narrative recorded.'));
    }
    host.appendChild(bodyWrap);

    if (detail) {
      const chips = [
        ...(detail.projects || []).map((p) => `#${p}`),
        ...(detail.tags || []),
        ...(detail.people || []).map((p) => `@${p}`),
      ];
      if (chips.length) {
        const tagWrap = el('div', 'node-detail-tags');
        chips.slice(0, 14).forEach((t) => tagWrap.appendChild(el('span', 'tag-chip', t)));
        host.appendChild(tagWrap);
      }
    }

    const actions = el('div', 'node-detail-actions');
    if (state.graph && (n.id !== state.graph.center_id || state.graphAllMode)) {
      const focusBtn = el('button', 'mini-btn accent', 'FOCUS GRAPH HERE');
      focusBtn.type = 'button';
      focusBtn.addEventListener('click', () => focusGraphNode(n.id));
      actions.appendChild(focusBtn);
    }
    const openBtn = el('button', 'mini-btn', 'OPEN IN FEED →');
    openBtn.type = 'button';
    const occurredAt = (detail && detail.occurred_at) || n.occurred_at || date;
    openBtn.addEventListener('click', () => openSpotHit({
      kind,
      id: n.id,
      title,
      excerpt: fullText.slice(0, 240),
      author_agent: author,
      date,
      occurred_at: occurredAt,
    }));
    actions.appendChild(openBtn);
    host.appendChild(actions);

    // Direct causal links (from full detail or current graph edges)
    const edges = (detail && Array.isArray(detail.edges) && detail.edges.length)
      ? detail.edges
      : ((state.graph && state.graph.edges) || [])
          .filter((e) => e.src_id === n.id || e.target_id === n.id)
          .map((e) => {
            const peerId = e.src_id === n.id ? e.target_id : e.src_id;
            const peer = state.graph.nodes.find((x) => x.id === peerId);
            return {
              rel_type: e.rel_type,
              peer_id: peerId,
              peer_title: (peer && peer.title) || peerId,
              peer_kind: (peer && peer.kind) || 'episode',
              direction: e.src_id === n.id ? 'outgoing' : 'incoming',
              peer_visibility: (peer && peer.visibility) || 'group',
              peer_discreet: Boolean(peer && peer.discreet),
              peer_dream_kind: (peer && peer.dream_kind) || null,
            };
          });
    if (edges.length) {
      const linkBox = el('div', 'node-links-block');
      const lt = el('div', 'node-links-title');
      lt.append(el('span', '', 'CONNECTED LINKS'), el('span', 'mono-dim', String(edges.length)));
      linkBox.appendChild(lt);
      edges.slice(0, 24).forEach((ed) => {
        const row = el('button', 'node-link-row');
        row.type = 'button';
        const arrow = ed.direction === 'incoming' ? '←' : '→';
        const relCls = ed.rel_type === 'linked_to' ? ' linked' : '';
        row.append(
          el('span', `node-link-rel${relCls}`, `${arrow} ${ed.rel_type}`),
          ...dreamBadges(ed, { compact: true }),
          ...privacyBadges(ed, { compact: true }),
          el('span', 'node-link-peer', ed.peer_title || ed.peer_id),
        );
        row.title = `${ed.rel_type}: ${ed.peer_title || ed.peer_id}`;
        row.addEventListener('click', () => {
          const inGraph = state.graph && state.graph.nodes.find((x) => x.id === ed.peer_id);
          if (inGraph) showGraphNodeDetail(inGraph);
          else focusGraphNode(ed.peer_id);
        });
        linkBox.appendChild(row);
      });
      host.appendChild(linkBox);
    }
  }

  function showGraphNodeDetail(n) {
    state.orbit.selectedId = n.id;
    state.graphDetailNode = n;
    $('graph-hop-badge').textContent = `${state.graphAllMode ? TIER_NAMES[n.hop] || 'LINKED' : `HOP ${n.hop}`} · ${(n.kind || 'episode').toUpperCase()}`;
    const cacheKey = `${n.kind || 'episode'}:${n.id}`;
    const cached = state.nodeDetailCache.get(cacheKey);
    renderGraphNodeDetailBody(n, cached || null);
    if (cached) return;
    const seq = ++nodeDetailSeq;
    invoke('get_graph_node', { kind: n.kind || null, id: n.id })
      .then((detail) => {
        if (!detail) return;
        state.nodeDetailCache.set(cacheKey, detail);
        if (state.nodeDetailCache.size > 60) {
          const oldest = state.nodeDetailCache.keys().next().value;
          if (oldest !== undefined) state.nodeDetailCache.delete(oldest);
        }
        if (seq === nodeDetailSeq && state.graphDetailNode && state.graphDetailNode.id === n.id) {
          renderGraphNodeDetailBody(n, detail);
        }
      })
      .catch(() => {});
  }

  // Trim to a pixel width; character counts misjudge capitals and wide glyphs.
  const measureCtx = document.createElement('canvas').getContext('2d');
  function fitText(text, font, maxW) {
    measureCtx.font = font;
    if (measureCtx.measureText(text).width <= maxW) return text;
    let lo = 0, hi = text.length;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (measureCtx.measureText(`${text.slice(0, mid)}…`).width <= maxW) lo = mid; else hi = mid - 1;
    }
    return `${text.slice(0, lo).trimEnd()}…`;
  }

  // Zoom about the middle of the stage rather than the SVG origin.
  function graphViewportTransform() {
    const { x, y, scale } = state.graphTransform;
    const { cx, cy, fit } = state._svgFrame;
    const k = scale * fit;
    return `translate(${x + cx * (1 - k)} ${y + cy * (1 - k)}) scale(${k})`;
  }
  function applyGraphTransform() {
    const vp = document.getElementById('graph-vp');
    if (vp) vp.setAttribute('transform', graphViewportTransform());
  }

  // Organic 360-degree radial + force-relaxed 2D layout:
  // Hop 0 sits at the heart, connected branches radiate naturally across the full width AND height
  // of the canvas with deterministic AABB non-overlap relaxation (zero rigid spreadsheet rows!).
  function layoutGraph2D(gData, stageW, stageH, cardH) {
    const cx = stageW / 2;
    const cy = stageH / 2;
    const pos = new Map();
    if (!gData.nodes.length) {
      state._svgFrame = { cx, cy, fit: 1 };
      return pos;
    }

    const adj = new Map();
    gData.nodes.forEach((n) => adj.set(n.id, []));
    gData.edges.forEach((e) => {
      if (adj.has(e.src_id) && adj.has(e.target_id)) {
        adj.get(e.src_id).push(e.target_id);
        adj.get(e.target_id).push(e.src_id);
      }
    });

    const aspect = Math.max(1.18, Math.min(1.85, (stageW || 900) / Math.max(360, stageH || 540)));
    const ringRy = [0, 170, 325, 480, 635];
    const ringRx = ringRy.map((ry) => Math.round(ry * Math.min(1.52, aspect * 0.96)));

    const byHop = new Map();
    gData.nodes.forEach((n) => {
      const h = Math.max(0, Math.min(4, Number(n.hop) || 0));
      if (!byHop.has(h)) byHop.set(h, []);
      byHop.get(h).push(n);
    });

    const sim = new Map();
    const angles = new Map();
    const makeNodeSim = (n, x, y) => {
      const isSel = state.orbit.selectedId === n.id;
      const isProm = isSel || n.hop === 0;
      const rLabel = state.evidenceOverlay ? nodeRigorLabel(n) : '';
      const w = isSel ? 232 : (n.hop === 0 ? 218 : 186);
      const h = rLabel ? (isProm ? 78 : 66) : (isProm ? 66 : 56);
      const entry = { n, x, y, w, h, hop: Math.max(0, Math.min(4, Number(n.hop) || 0)) };
      sim.set(n.id, entry);
      return entry;
    };

    (byHop.get(0) || []).forEach((n) => {
      makeNodeSim(n, 0, 0);
      angles.set(n.id, 0);
    });

    // Place hop 1 evenly around 360 deg; outer hops fan cleanly from their parent's sector angle
    for (let h = 1; h <= 4; h++) {
      const list = byHop.get(h) || [];
      if (!list.length) continue;
      const rx = ringRx[h];
      const ry = ringRy[h];

      if (h === 1) {
        const startA = -Math.PI * 0.5 + 0.32;
        list.forEach((n, i) => {
          const a = startA + (i / list.length) * Math.PI * 2;
          angles.set(n.id, a);
          makeNodeSim(n, Math.cos(a) * rx, Math.sin(a) * ry);
        });
      } else {
        // Compute desired angle from already-placed lower-hop neighbors so causal chains flow outward smoothly
        const scored = list.map((n, idx) => {
          const parents = (adj.get(n.id) || [])
            .map((pid) => sim.get(pid))
            .filter((p) => p && p.hop < h);
          let targetA;
          if (parents.length) {
            let sx = 0, sy = 0;
            parents.forEach((p) => {
              const pa = Math.atan2(p.y / Math.max(1, ry), p.x / Math.max(1, rx));
              sx += Math.cos(pa);
              sy += Math.sin(pa);
            });
            targetA = Math.atan2(sy, sx);
          } else {
            targetA = (idx / Math.max(1, list.length)) * Math.PI * 2;
          }
          return { n, targetA };
        });
        scored.sort((a, b) => a.targetA - b.targetA);

        // Enforce gentle angular spacing around the ring so siblings fan out without piling up
        const minGap = Math.min(0.46, (Math.PI * 2) / Math.max(list.length, 5) * 0.86);
        const placedA = scored.map((s) => s.targetA);
        for (let pass = 0; pass < 8; pass++) {
          for (let i = 0; i < placedA.length; i++) {
            const j = (i + 1) % placedA.length;
            let diff = placedA[j] - placedA[i];
            if (j === 0) diff += Math.PI * 2;
            if (diff < minGap) {
              const push = (minGap - diff) * 0.5;
              placedA[i] -= push;
              placedA[j] += push;
            }
          }
        }

        scored.forEach(({ n }, i) => {
          const a = placedA[i];
          // Subtle radial stagger on dense outer rings creates organic constellation breathing room
          const stagger = list.length >= 6 ? ((i % 2 === 0 ? -1 : 1) * 24) : 0;
          angles.set(n.id, a);
          makeNodeSim(n, Math.cos(a) * (rx + stagger), Math.sin(a) * (ry + stagger * 0.72));
        });
      }
    }

    // Deterministic box-aware force relaxation: causal edge spring + soft ring pull + zero card overlap
    const nodesArr = [...sim.values()];
    const PAD_X = 28;
    const PAD_Y = 24;
    for (let iter = 0; iter < 72; iter++) {
      // 1. Causal edge spring attraction (pulls linked chains into natural clusters)
      gData.edges.forEach((e) => {
        const a = sim.get(e.src_id);
        const b = sim.get(e.target_id);
        if (!a || !b) return;
        const dx = b.x - a.x;
        const dy = b.y - a.y;
        const dist = Math.hypot(dx, dy) || 1;
        const ideal = (a.w + b.w) * 0.5 + 78;
        const delta = (dist - ideal) * 0.042;
        const fx = (dx / dist) * delta;
        const fy = (dy / dist) * delta;
        if (a.hop > 0) { a.x += fx; a.y += fy; }
        if (b.hop > 0) { b.x -= fx; b.y -= fy; }
      });

      // 2. Soft elliptical shell gravity so hops remain legible & balanced in 360 deg
      for (let i = 0; i < nodesArr.length; i++) {
        const u = nodesArr[i];
        if (u.hop === 0) { u.x = 0; u.y = 0; continue; }
        const rx = ringRx[u.hop];
        const ry = ringRy[u.hop];
        const a = Math.atan2(u.y / ry, u.x / rx);
        const tx = Math.cos(a) * rx;
        const ty = Math.sin(a) * ry;
        u.x += (tx - u.x) * 0.032;
        u.y += (ty - u.y) * 0.032;
      }

      // 3. Hard AABB card-to-card non-overlap repulsion
      for (let i = 0; i < nodesArr.length; i++) {
        const a = nodesArr[i];
        for (let j = i + 1; j < nodesArr.length; j++) {
          const b = nodesArr[j];
          const dx = b.x - a.x;
          const dy = b.y - a.y;
          const minX = (a.w + b.w) * 0.5 + PAD_X;
          const minY = (a.h + b.h) * 0.5 + PAD_Y;
          const ox = minX - Math.abs(dx);
          const oy = minY - Math.abs(dy);
          if (ox > 0 && oy > 0) {
            const wa = a.hop === 0 ? 0 : (b.hop === 0 ? 1 : 0.5);
            const wb = 1 - wa;
            // Favor vertical spreading slightly when overlapping so graphs use stage height gracefully
            if (ox * 0.78 < oy) {
              const s = dx >= 0 ? 1 : -1;
              a.x -= s * ox * wa;
              b.x += s * ox * wb;
            } else {
              const s = dy >= 0 ? 1 : -1;
              a.y -= s * oy * wa;
              b.y += s * oy * wb;
            }
          }
        }
      }
    }

    // Center relaxed bounding box cleanly on the stage and auto-fit with breathing room
    let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
    nodesArr.forEach((u) => {
      minX = Math.min(minX, u.x - u.w * 0.5);
      maxX = Math.max(maxX, u.x + u.w * 0.5);
      minY = Math.min(minY, u.y - u.h * 0.5);
      maxY = Math.max(maxY, u.y + u.h * 0.5);
    });
    const midX = (minX + maxX) * 0.5;
    const midY = (minY + maxY) * 0.5;
    const boxW = Math.max(1, (maxX - minX) + 56);
    const boxH = Math.max(1, (maxY - minY) + 56);
    nodesArr.forEach((u) => {
      pos.set(u.n.id, { x: cx + (u.x - midX), y: cy + (u.y - midY), w: u.w, h: u.h });
    });
    state._svgFrame = { cx, cy, fit: Math.min(1.04, stageW / boxW, stageH / boxH) };
    return pos;
  }

  function renderCausalGraph2D() {
    const svg = $('causal-svg');
    clear(svg);
    const gData = state.graph;
    if (!gData || !gData.nodes.length) return;
    const rect = svg.getBoundingClientRect();
    if (!rect.width) return;
    const cardH = state.evidenceOverlay && gData.nodes.some(nodeRigorLabel) ? 66 : 56;
    const pos = layoutGraph2D(gData, rect.width, rect.height, cardH);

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

    const vp = svgEl('g', { id: 'graph-vp', transform: graphViewportTransform() });
    const centerPos = pos.get(gData.center_id);
    if (centerPos) {
      const aspect = Math.max(1.18, Math.min(1.85, rect.width / Math.max(360, rect.height)));
      const guideRy = [170, 325, 480, 635];
      const maxH = Math.max(1, Math.min(4, state.graphMaxHops || 2));
      for (let h = 0; h < maxH; h++) {
        const ry = guideRy[h];
        const rx = Math.round(ry * Math.min(1.52, aspect * 0.96));
        vp.appendChild(svgEl('ellipse', {
          cx: centerPos.x,
          cy: centerPos.y,
          rx,
          ry,
          fill: 'none',
          stroke: h === 0 ? pal.ring1 : pal.ring2,
          'stroke-width': 1,
          'stroke-dasharray': h === 0 ? 'none' : '4 6',
        }));
      }
    }

    const edgeEls = [];
    const nodeEls = new Map();
    const edgeAdj = new Map();
    gData.nodes.forEach((n) => edgeAdj.set(n.id, new Set([n.id])));

    gData.edges.forEach((e) => {
      const p1 = pos.get(e.src_id), p2 = pos.get(e.target_id);
      if (!p1 || !p2) return;
      if (edgeAdj.has(e.src_id)) edgeAdj.get(e.src_id).add(e.target_id);
      if (edgeAdj.has(e.target_id)) edgeAdj.get(e.target_id).add(e.src_id);

      const isEvidence = EVIDENCE_REL_TYPES.has(e.rel_type);
      const isCaused = e.rel_type === 'caused_by';
      const stroke = (state.evidenceOverlay && isEvidence)
        ? evidenceEdgeColor(e.rel_type)
        : (isCaused ? pal.caused : pal.linked);

      // Route cleanly from facing side (left/right OR top/bottom) so 360-degree connections stay organic
      const dx = p2.x - p1.x;
      const dy = p2.y - p1.y;
      const horizDom = Math.abs(dx) / Math.max(1, (p1.w + p2.w) * 0.5) >= Math.abs(dy) / Math.max(1, (p1.h + p2.h) * 0.5);
      let x1, y1, x2, y2, d;
      if (horizDom) {
        const dir = dx >= 0 ? 1 : -1;
        x1 = p1.x + dir * (p1.w * 0.5);
        y1 = p1.y;
        x2 = p2.x - dir * (p2.w * 0.5);
        y2 = p2.y;
        const bend = Math.max(28, Math.abs(x2 - x1) * 0.44);
        d = `M ${x1} ${y1} C ${x1 + dir * bend} ${y1} ${x2 - dir * bend} ${y2} ${x2} ${y2}`;
      } else {
        const dir = dy >= 0 ? 1 : -1;
        x1 = p1.x;
        y1 = p1.y + dir * (p1.h * 0.5);
        x2 = p2.x;
        y2 = p2.y - dir * (p2.h * 0.5);
        const bend = Math.max(26, Math.abs(y2 - y1) * 0.46);
        d = `M ${x1} ${y1} C ${x1} ${y1 + dir * bend} ${x2} ${y2 - dir * bend} ${x2} ${y2}`;
      }

      const mainPath = svgEl('path', {
        d, fill: 'none', stroke,
        class: 'graph-edge-path',
        'stroke-width': isCaused || isEvidence ? 1.85 : 1.3,
        'stroke-opacity': pal.light ? 0.78 : 0.58,
        'stroke-dasharray': isCaused || (isEvidence && e.rel_type !== 'contradicts' && e.rel_type !== 'supersedes') ? 'none' : '5 4',
        'marker-end': isCaused ? 'url(#arrow-caused)' : 'url(#arrow-linked)',
      });
      vp.appendChild(mainPath);
      edgeEls.push({ el: mainPath, src: e.src_id, dst: e.target_id });
      if ((isCaused || isEvidence) && pal.bloom) {
        const glowPath = svgEl('path', { d, fill: 'none', stroke, 'stroke-width': 2, 'stroke-opacity': 0.72, filter: 'url(#glow-cyan)', class: 'edge-pulse graph-edge-path' });
        vp.appendChild(glowPath);
        edgeEls.push({ el: glowPath, src: e.src_id, dst: e.target_id });
      }
    });

    const setHover2D = (hid) => {
      const nbrs = hid ? (edgeAdj.get(hid) || new Set([hid])) : null;
      nodeEls.forEach((nodeEl, nid) => {
        nodeEl.classList.toggle('dimmed', Boolean(nbrs && !nbrs.has(nid)));
      });
      edgeEls.forEach(({ el: pEl, src, dst }) => {
        const isHot = Boolean(hid && (src === hid || dst === hid));
        pEl.classList.toggle('hot', isHot);
        pEl.classList.toggle('dimmed', Boolean(hid && !isHot));
      });
    };

    gData.nodes.forEach((n) => {
      const p = pos.get(n.id);
      if (!p) return;
      const isSel = state.orbit.selectedId === n.id;
      const isProminent = isSel || n.hop === 0;
      const rLabel = state.evidenceOverlay ? nodeRigorLabel(n) : '';
      const w = p.w;
      const h = p.h;
      const accent = colorFor(n.author_agent);
      const g = svgEl('g', { transform: `translate(${p.x - w / 2} ${p.y - h / 2})`, class: 'graph-node' });
      g.appendChild(svgEl('rect', {
        width: w, height: h,
        fill: isSel ? (pal.light ? '#ffffff' : '#101829') : (n.hop === 0 ? pal.nodeCenterBg : pal.nodeBg),
        stroke: isProminent ? accent : pal.nodeStroke,
        'stroke-width': isSel ? 2.6 : (n.hop === 0 ? 1.8 : 1.2),
        filter: (isProminent && pal.bloom) ? 'url(#glow-cyan)' : 'none',
      }));
      g.appendChild(svgEl('rect', { width: isSel ? 5 : 4, height: h, fill: accent }));
      const topText = svgEl('text', { x: 12, y: 17, fill: accent, 'font-family': '"Kiroku Mono", ui-monospace, Consolas, monospace', 'font-size': isSel ? 10.5 : 10, 'font-weight': 800 });
      topText.textContent = `${displayNameFor(n.author_agent).toUpperCase().slice(0, 14)} · HOP ${n.hop}`;
      g.appendChild(topText);
      const titleText = svgEl('text', { x: 12, y: 35, fill: isSel ? (pal.light ? '#0c1815' : '#ffffff') : pal.nodeTitle, 'font-family': '"Kiroku Sans", -apple-system, "Segoe UI", system-ui, sans-serif', 'font-size': isSel ? 12.5 : 11.5, 'font-weight': isSel ? 750 : 700 });
      titleText.textContent = fitText(n.title, `${isSel ? 750 : 700} ${isSel ? 12.5 : 11.5}px "Kiroku Sans", -apple-system, "Segoe UI", system-ui, sans-serif`, w - 22);
      const tip = svgEl('title');
      tip.textContent = n.title;
      g.appendChild(tip);
      g.appendChild(titleText);
      if (rLabel) {
        const rCol = epistemicColor(n.epistemic_status || n.investigation_status);
        g.appendChild(svgEl('rect', { x: 12, y: 43, width: w - 22, height: 15, fill: pal.light ? 'rgba(0,0,0,0.04)' : 'rgba(255,255,255,0.05)', stroke: rCol, 'stroke-width': 0.9 }));
        const rt = svgEl('text', { x: 17, y: 54, fill: rCol, 'font-family': '"Kiroku Mono", ui-monospace, Consolas, monospace', 'font-size': 9, 'font-weight': 800 });
        rt.textContent = rLabel;
        g.appendChild(rt);
      } else if (n.date) {
        const dtText = svgEl('text', { x: 12, y: h - 8, fill: pal.nodeDate, 'font-family': '"Kiroku Mono", ui-monospace, Consolas, monospace', 'font-size': 9.5 });
        dtText.textContent = n.date;
        g.appendChild(dtText);
      }
      g.addEventListener('mouseenter', () => setHover2D(n.id));
      g.addEventListener('mouseleave', () => setHover2D(null));
      g.addEventListener('click', (ev) => { ev.stopPropagation(); showGraphNodeDetail(n); if (!state.graph3dMode && !state.graphAllMode) renderCausalGraph2D(); });
      g.addEventListener('dblclick', (ev) => { ev.stopPropagation(); focusGraphNode(n.id); });
      nodeEls.set(n.id, g);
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
      // 1. Floating callout cards (top-most first) behave identically to nodes + pause orbit on hover!
      for (let i = state.projectedLabels3d.length - 1; i >= 0; i--) {
        const lb = state.projectedLabels3d[i];
        if (mx >= lb.bx && mx <= lb.bx + lb.bw && my >= lb.by && my <= lb.by + lb.bh) {
          return lb.node;
        }
      }
      // 2. Node diamond/square markers
      for (let i = state.projected3d.length - 1; i >= 0; i--) {
        const it = state.projected3d[i];
        const hitR = (it.node.hop === 0 || it.node.id === state.orbit.selectedId ? 24 : 17) * Math.max(0.75, it.scale);
        if (Math.hypot(mx - it.sx, my - it.sy) <= hitR) return it.node;
      }
      return null;
    };

    c3d.addEventListener('mousedown', (e) => {
      state.orbit.dragging = true;
      state.orbit.panning = Boolean(e.shiftKey || e.button === 1 || e.button === 2);
      moved = false;
      lx = e.clientX; ly = e.clientY;
    });
    c3d.addEventListener('contextmenu', (e) => { e.preventDefault(); });
    window.addEventListener('mousemove', (e) => {
      if (state.orbit.dragging) {
        const dx = e.clientX - lx, dy = e.clientY - ly;
        if (Math.abs(dx) + Math.abs(dy) > 3) moved = true;
        lx = e.clientX; ly = e.clientY;
        if (state.graph3dMode && !state.orbit.panning) {
          state.orbit.yaw += dx * 0.008;
          state.orbit.pitch = Math.max(-1.25, Math.min(1.25, state.orbit.pitch + dy * 0.008));
        } else if (state.graph3dMode && state.orbit.panning) {
          state.orbit.panX = (state.orbit.panX || 0) + dx;
          state.orbit.panY = (state.orbit.panY || 0) + dy;
        } else {
          state.graphTransform.x += dx;
          state.graphTransform.y += dy;
        }
      } else if (state.view === 'graph' && (state.graph3dMode || state.graphAllMode)) {
        const overCanvas = e.target === c3d;
        state.orbit.pointerInside = overCanvas;
        if (overCanvas) {
          const rect = c3d.getBoundingClientRect();
          state.orbit.pointerX = e.clientX - rect.left;
          state.orbit.pointerY = e.clientY - rect.top;
        }
        const hit = overCanvas ? hitTest3D(e.clientX, e.clientY) : null;
        state.orbit.hoverId = hit ? hit.id : null;
        c3d.style.cursor = hit ? 'pointer' : 'grab';
      }
    });
    window.addEventListener('mouseup', () => { state.orbit.dragging = false; state.orbit.panning = false; });

    c3d.addEventListener('click', (e) => {
      if (moved) return;
      const hit = hitTest3D(e.clientX, e.clientY);
      if (hit) {
        showGraphNodeDetail(hit);
        if (state.graphAllMode) renderHubList();
      } else if (state.graphAllMode && state.orbit.selectedId) {
        state.orbit.selectedId = null;
        state.graphDetailNode = null;
        $('graph-hop-badge').textContent = 'GALAXY';
        const detailHost = $('graph-node-detail');
        clear(detailHost);
        detailHost.appendChild(el('div', 'empty-state', 'Hover or click any star in the galaxy to inspect it. Scroll to zoom in, Shift-drag to pan, or double-click a star to focus its causal web.'));
        renderHubList();
      }
    });
    c3d.addEventListener('dblclick', (e) => {
      const hit = hitTest3D(e.clientX, e.clientY);
      if (hit) focusGraphNode(hit.id);
    });
    c3d.addEventListener('mouseleave', () => {
      state.orbit.pointerInside = false;
      if (!state.orbit.dragging) state.orbit.hoverId = null;
    });
    c3d.addEventListener('wheel', (e) => {
      e.preventDefault();
      state.orbit.zoom = Math.max(0.45, Math.min(4.5, state.orbit.zoom * (e.deltaY < 0 ? 1.09 : 0.92)));
    }, { passive: false });

    // 2D SVG Pan/Zoom
    const svg = $('causal-svg');
    let drag2d = false, sx = 0, sy = 0, ox = 0, oy = 0;
    svg.addEventListener('mousedown', (e) => { drag2d = true; sx = e.clientX; sy = e.clientY; ox = state.graphTransform.x; oy = state.graphTransform.y; });
    window.addEventListener('mousemove', (e) => {
      if (!drag2d) return;
      state.graphTransform.x = ox + (e.clientX - sx);
      state.graphTransform.y = oy + (e.clientY - sy);
      applyGraphTransform();
    });
    window.addEventListener('mouseup', () => { drag2d = false; });
    svg.addEventListener('wheel', (e) => {
      e.preventDefault();
      state.graphTransform.scale = Math.max(0.45, Math.min(4.5, state.graphTransform.scale * (e.deltaY < 0 ? 1.1 : 0.91)));
      applyGraphTransform();
    }, { passive: false });

    const GRAPH_PREFS_KEY = 'kiroku.graph.prefs';
    const saveGraphPrefs = () => {
      try {
        localStorage.setItem(GRAPH_PREFS_KEY, JSON.stringify({
          dim3d: Boolean(state.graph3dMode),
          allMode: Boolean(state.graphAllMode),
          maxHops: Math.max(1, Math.min(4, Number(state.graphMaxHops) || 2)),
          evidence: state.evidenceOverlayTouched ? Boolean(state.evidenceOverlay) : null,
        }));
      } catch (_) { /* storage disabled */ }
    };
    const syncGraphHopUi = () => {
      const seg = $('graph-hop-seg');
      if (!seg) return;
      seg.classList.toggle('hidden', state.graphAllMode);
      seg.querySelectorAll('.seg-btn[data-hops]').forEach((btn) => {
        const h = Number(btn.dataset.hops);
        const active = h === state.graphMaxHops;
        btn.classList.toggle('active', active);
        btn.setAttribute('aria-pressed', String(active));
      });
    };
    state._saveGraphPrefs = saveGraphPrefs;
    state._syncGraphHopUi = syncGraphHopUi;

    const syncGraphSurface = () => {
      const useCanvas = state.graph3dMode || state.graphAllMode;
      $('btn-dim-3d').classList.toggle('active', state.graph3dMode);
      $('btn-dim-2d').classList.toggle('active', !state.graph3dMode);
      $('btn-graph-scope').classList.toggle('active', state.graphAllMode);
      $('btn-graph-scope').setAttribute('aria-pressed', String(state.graphAllMode));
      syncGraphHopUi();
      $('causal-3d').classList.toggle('hidden', !useCanvas);
      $('graph-3d-hint').classList.toggle('hidden', !useCanvas || !(state.graph && state.graph.nodes.length));
      $('graph-ev-legend').classList.toggle('centered', !useCanvas); // the 2D columns leave the middle free
      $('graph-3d-hint').textContent = state.graph3dMode
        ? 'DRAG TO ORBIT · SHIFT-DRAG TO PAN · SCROLL TO ZOOM · CLICK NODE · DOUBLE-CLICK TO FOCUS'
        : 'DRAG TO PAN · SCROLL TO ZOOM · CLICK NODE · DOUBLE-CLICK TO FOCUS';
      $('causal-svg').classList.toggle('hidden', useCanvas);
      if (!useCanvas) renderCausalGraph2D();
    };
    const setGraphDim = (is3d) => {
      state.graph3dMode = is3d;
      saveGraphPrefs();
      syncGraphSurface();
    };
    state._syncGraphSurface = syncGraphSurface;
    state._setGraphDim = setGraphDim;

    $('btn-graph-scope').addEventListener('click', () => {
      const nextFocus = state.graphAllMode;
      state.graphAllMode = !nextFocus;
      saveGraphPrefs();
      loadGraph(state.orbit.selectedId || null, nextFocus);
    });
    const hopSeg = $('graph-hop-seg');
    if (hopSeg) {
      hopSeg.querySelectorAll('.seg-btn[data-hops]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const nextHops = Math.max(1, Math.min(4, Number(btn.dataset.hops) || 2));
          if (nextHops === state.graphMaxHops && !state.graphAllMode) return;
          state.graphMaxHops = nextHops;
          saveGraphPrefs();
          syncGraphHopUi();
          const centerId = (state.graph && state.graph.center_id) || state.orbit.selectedId || null;
          loadGraph(centerId, true);
        });
      });
    }
    $('btn-dim-2d').addEventListener('click', () => setGraphDim(false));
    $('btn-dim-3d').addEventListener('click', () => setGraphDim(true));
    $('btn-zoom-in').addEventListener('click', () => {
      if (state.graph3dMode || state.graphAllMode) state.orbit.zoom = Math.min(4.5, state.orbit.zoom * 1.18);
      else { state.graphTransform.scale = Math.min(4.5, state.graphTransform.scale * 1.18); applyGraphTransform(); }
    });
    $('btn-zoom-out').addEventListener('click', () => {
      if (state.graph3dMode || state.graphAllMode) state.orbit.zoom = Math.max(0.45, state.orbit.zoom * 0.85);
      else { state.graphTransform.scale = Math.max(0.45, state.graphTransform.scale * 0.85); applyGraphTransform(); }
    });
    $('btn-zoom-reset').addEventListener('click', () => {
      state.orbit = { ...state.orbit, yaw: 0.42, pitch: 0.48, zoom: 0.96, panX: 0, panY: 0 };
      state.graphTransform = { x: 0, y: 0, scale: 1 };
      if (!state.graph3dMode && !state.graphAllMode) applyGraphTransform();
    });
    $('btn-evidence-mode').addEventListener('click', () => {
      state.evidenceOverlayTouched = true;
      state.evidenceOverlay = !state.evidenceOverlay;
      saveGraphPrefs();
      syncEvidenceUi();
      if (!state.graph3dMode && !state.graphAllMode) renderCausalGraph2D();
    });
    syncGraphHopUi();

    // Graph traversal Back button & searchable left rail
    const backBtn = $('btn-graph-back');
    if (backBtn) {
      backBtn.addEventListener('click', () => {
        const prev = state.graphHistory.pop();
        updateGraphBackBtn();
        if (prev) {
          loadGraph(prev.centerId, !prev.allMode);
          saveGraphPrefs();
        }
      });
    }
    const gSearch = $('graph-search-input');
    const gClear = $('btn-graph-search-clear');
    const runGraphSearch = (raw) => {
      const q = String(raw || '').trim();
      state.graphSearchQuery = q;
      if (gClear) gClear.classList.toggle('hidden', !q);
      clearTimeout(graphSearchTimer);
      if (!q) {
        state.graphSearchResults = null;
        state.graphSearchLoading = false;
        renderHubList({ force: true });
        return;
      }
      state.graphSearchLoading = true;
      renderHubList({ force: true });
      const seq = ++graphSearchSeq;
      graphSearchTimer = setTimeout(async () => {
        try {
          const res = await invoke('spotlight_search', { query: q, kind: null, limit: 30 });
          if (seq !== graphSearchSeq) return;
          const hits = ((res && res.hits) || []).filter((h) => h.kind === 'episode' || h.kind === 'chapter');
          state.graphSearchResults = hits;
        } catch {
          if (seq !== graphSearchSeq) return;
          state.graphSearchResults = [];
        } finally {
          if (seq === graphSearchSeq) {
            state.graphSearchLoading = false;
            renderHubList({ force: true });
          }
        }
      }, 170);
    };
    if (gSearch) {
      gSearch.addEventListener('input', (e) => runGraphSearch(e.target.value));
      gSearch.addEventListener('keydown', (e) => {
        if (e.key === 'Escape' && gSearch.value) {
          e.stopPropagation();
          gSearch.value = '';
          runGraphSearch('');
        }
      });
    }
    if (gClear) {
      gClear.addEventListener('click', () => {
        if (gSearch) { gSearch.value = ''; gSearch.focus(); }
        runGraphSearch('');
      });
    }
  }

  // ---- MEMORY & CORE ----
  async function loadMemoryAndFacts({ live = false, animate = live } = {}) {
    state.coreSections = await invoke('list_core_sections');
    if (live) {
      state.coreHistoryCache.clear();
      state.coreHistoryOpen.clear();
    }
    const scopes = coreScopes();
    if (!scopes.includes(state.selectedScope)) {
      const preferred = state.configOriginal && state.configOriginal.default_agent_id;
      state.selectedScope = scopes.includes(preferred) ? preferred : scopes[0] || null;
    }
    state._memoryStale = false;
    renderCoreTabs();
    renderCoreSections();
    await loadFacts({ live, animate });
  }

  const coreScopes = () => [...new Set(state.coreSections.map((s) => s.scope))];
  const SCOPE_FILTER_MIN = 10;
  let lastCoreTabsSig = '';
  let lastCoreSectionsSig = '';

  function renderCoreTabs({ force = false } = {}) {
    const host = $('core-scope-tabs');
    const scopes = coreScopes();
    const filterable = scopes.length > SCOPE_FILTER_MIN;
    $('scope-filter').classList.toggle('hidden', !filterable);
    if (!filterable) state.scopeFilter = '';
    if ($('scope-filter-input').value !== state.scopeFilter) $('scope-filter-input').value = state.scopeFilter;
    const q = state.scopeFilter.trim().toLowerCase();
    const shown = scopes.filter((sc) => sc.toLowerCase().includes(q) || displayNameFor(sc).toLowerCase().includes(q));
    $('scope-filter-count').textContent = q ? `${shown.length} of ${scopes.length}` : `${scopes.length} scopes`;
    const sig = `${shown.map((sc) => `${sc}:${displayNameFor(sc)}:${avatarSigFor(sc)}`).join(',')}|${state.selectedScope || ''}|${state.theme}`;
    if (!force && sig === lastCoreTabsSig && host.childElementCount > 0) return;
    lastCoreTabsSig = sig;
    clear(host);
    if (scopes.length && !shown.length) { host.appendChild(el('span', 'mono-dim', 'No matching scope.')); return; }
    shown.forEach((sc) => {
      const btn = el('button', 'scope-tab' + (sc === state.selectedScope ? ' active' : ''));
      btn.type = 'button';
      btn.dataset.scope = sc;
      const scLow = sc.toLowerCase();
      const scLabel = (scLow === 'group' || scLow === 'user') ? sc : displayNameFor(sc);
      if (scLabel.toLowerCase() !== scLow) btn.title = `${scLabel} (${sc})`;
      btn.append(makeAgentAvatar(sc, { size: 17 }), el('span', '', scLabel));
      btn.addEventListener('click', () => selectScope(sc));
      host.appendChild(btn);
    });
  }

  function selectScope(sc) {
    state.selectedScope = sc;
    [...$('core-scope-tabs').children].forEach((b) => b.classList.toggle('active', b.dataset.scope === sc));
    renderCoreSections();
    $('core-sections').scrollTop = 0;
  }

  async function toggleCoreHistory(scope, section) {
    const key = `${scope}:${section}`;
    const existing = state.coreHistoryOpen.get(key);
    if (existing) {
      state.coreHistoryOpen.delete(key);
      renderCoreSections({ force: true });
      return;
    }
    const cached = state.coreHistoryCache.get(key);
    if (cached) {
      state.coreHistoryOpen.set(key, { idx: 0, loading: false, error: null, revisions: cached });
      renderCoreSections({ force: true });
      return;
    }
    state.coreHistoryOpen.set(key, { idx: 0, loading: true, error: null, revisions: [] });
    renderCoreSections({ force: true });
    try {
      const revs = await invoke('get_core_history', { scope, section });
      const list = Array.isArray(revs) ? revs : [];
      state.coreHistoryCache.set(key, list);
      if (state.coreHistoryOpen.has(key)) {
        state.coreHistoryOpen.set(key, { idx: 0, loading: false, error: null, revisions: list });
        renderCoreSections({ force: true });
      }
    } catch (err) {
      if (state.coreHistoryOpen.has(key)) {
        state.coreHistoryOpen.set(key, { idx: 0, loading: false, error: errText(err), revisions: [] });
        renderCoreSections({ force: true });
      }
    }
  }

  function makeCoreEditorChip(agentId) {
    const aid = String(agentId || '').trim();
    if (!aid) return null;
    const chip = el('span', 'core-editor-chip');
    chip.appendChild(makeAgentAvatar(aid, { size: 15, cornerBadge: false }));
    const lbl = displayNameFor(aid);
    const nm = el('span', '', lbl);
    nm.style.color = colorFor(aid);
    chip.appendChild(nm);
    chip.title = lbl.toLowerCase() !== aid.toLowerCase() ? `Edited by ${lbl} (${aid})` : `Edited by ${lbl}`;
    return chip;
  }

  function renderCoreSections({ force = false } = {}) {
    const host = $('core-sections');
    const items = state.coreSections.filter((s) => s.scope === state.selectedScope);
    const revSig = items.map((s) => {
      const st = state.coreHistoryOpen.get(`${s.scope}:${s.section}`);
      return st ? `${st.idx}:${st.loading ? 1 : 0}:${st.revisions.length}:${st.error ? 1 : 0}` : '-';
    }).join(',');
    const sig = `${state.selectedScope || ''}|${state.theme}|${revSig}|${items.map((s) => `${s.section}:${s.version}:${s.updated_by || ''}:${s.history_count || 0}:${s.updated_at}:${fnv1a36(s.content)}`).join('|')}`;
    if (!force && sig === lastCoreSectionsSig && host.childElementCount > 0) return;
    lastCoreSectionsSig = sig;
    const keepScroll = host.scrollTop;
    clear(host);
    if (!state.coreSections.length) { host.appendChild(el('div', 'empty-state', 'No core memory sections yet.')); return; }
    items.forEach((s) => {
      const key = `${s.scope}:${s.section}`;
      const revState = state.coreHistoryOpen.get(key);
      const activeRev = (revState && !revState.loading && revState.revisions.length)
        ? (revState.revisions[revState.idx] || revState.revisions[0])
        : null;
      const shownVersion = activeRev ? activeRev.version : s.version;
      const shownContent = activeRev ? activeRev.content : s.content;
      const shownUpdatedAt = activeRev ? activeRev.updated_at : s.updated_at;
      const shownEditor = activeRev
        ? (activeRev.author_agent || s.updated_by || (s.scope !== 'group' && s.scope !== 'user' ? s.scope : null))
        : (s.updated_by || (s.scope !== 'group' && s.scope !== 'user' ? s.scope : null));

      const card = el('div', 'core-card');
      card.dataset.section = s.section;
      card.style.borderLeft = `4px solid ${colorFor(s.scope)}`;
      const head = el('div', 'core-card-head');
      const hl = el('div', 'core-card-hl');
      hl.appendChild(el('span', 'mono-strong', s.section));

      const verBtn = el('button', 'core-ver-btn' + (revState ? ' open' : ''), `v${shownVersion}${revState ? ' ▴' : ' ▾'}`);
      verBtn.type = 'button';
      verBtn.title = `Revision history (${s.history_count || s.version})`;
      verBtn.addEventListener('click', () => toggleCoreHistory(s.scope, s.section));
      hl.appendChild(verBtn);

      if (s.scope === 'group' || s.scope === 'user' || (shownEditor && shownEditor !== s.scope)) {
        const editorChip = makeCoreEditorChip(shownEditor);
        if (editorChip) hl.appendChild(editorChip);
      }

      const hr = el('div', 'core-card-hr');
      hr.appendChild(stampEl(shownUpdatedAt));
      head.append(hl, hr);
      card.appendChild(head);

      if (revState) {
        const bar = el('div', 'core-rev-bar');
        if (revState.loading) {
          bar.appendChild(el('span', 'mono-dim', 'Loading revision history…'));
        } else if (revState.error) {
          bar.appendChild(el('span', 'mono-dim', `History unavailable: ${revState.error}`));
        } else if (revState.revisions.length) {
          const total = revState.revisions.length;
          const idx = Math.max(0, Math.min(total - 1, revState.idx));
          const nav = el('div', 'core-rev-nav');
          // revisions[] is newest-first: ‹ steps older (idx + 1), › steps newer (idx - 1)
          const prevBtn = el('button', 'core-rev-step', '‹');
          prevBtn.type = 'button';
          prevBtn.title = 'Older';
          prevBtn.disabled = idx >= total - 1;
          prevBtn.addEventListener('click', () => {
            revState.idx = Math.min(total - 1, idx + 1);
            renderCoreSections({ force: true });
          });
          const nextBtn = el('button', 'core-rev-step', '›');
          nextBtn.type = 'button';
          nextBtn.title = 'Newer';
          nextBtn.disabled = idx <= 0;
          nextBtn.addEventListener('click', () => {
            revState.idx = Math.max(0, idx - 1);
            renderCoreSections({ force: true });
          });
          nav.append(
            prevBtn,
            el('span', 'mono-bright', `v${activeRev.version} · ${total - idx}/${total}`),
            nextBtn,
          );
          const meta = el('div', 'core-rev-meta');
          if (idx > 0) {
            const latestBtn = el('button', 'mini-btn', 'LATEST');
            latestBtn.type = 'button';
            latestBtn.addEventListener('click', () => {
              revState.idx = 0;
              renderCoreSections({ force: true });
            });
            meta.appendChild(latestBtn);
          } else {
            meta.appendChild(el('span', 'mono-dim', 'CURRENT'));
          }
          bar.append(nav, meta);
          if (activeRev && activeRev.reason) {
            bar.appendChild(el('div', 'core-rev-reason', `REASON: ${activeRev.reason}`));
          }
        } else {
          bar.appendChild(el('span', 'mono-dim', 'Single revision (v1)'));
        }
        card.appendChild(bar);
      }

      const bodyEl = el('div', 'core-card-body');
      bodyEl.appendChild(renderSafeMarkdown(shownContent));
      card.appendChild(bodyEl);
      host.appendChild(card);
    });
    host.scrollTop = keepScroll;
  }

  const FACT_LIMIT = 500;
  const FACT_DEFAULT_OPEN_SUBJECTS = 5;
  let factSeq = 0;
  async function loadFacts({ append = false, live = false, animate = live } = {}) {
    const includeRetired = state.includeRetiredFacts;
    const seq = append ? factSeq : ++factSeq;
    const offset = append ? state.facts.length : 0;
    const reqLimit = append
      ? FACT_LIMIT
      : (live && state.facts.length > FACT_LIMIT ? Math.min(LIVE_MAX_KEEP, state.facts.length) : FACT_LIMIT);
    if (append) {
      if (state.factsLoadingMore) return;
      state.factsLoadingMore = true;
      renderFacts();
    }
    try {
      const rows = await invoke('list_facts', {
        includeRetired,
        latestOnly: true,
        limit: reqLimit,
        offset,
      });
      if (includeRetired !== state.includeRetiredFacts || seq !== factSeq) {
        if (append) state.factsLoadingMore = false;
        return;
      }
      state.factsHasMore = rows.length >= reqLimit;
      state.facts = append ? [...state.facts, ...rows] : rows;
      state.factsLoadingMore = false;
      // Only invalidate cached history when a fact's revision count or latest id actually changed;
      // silently refresh the currently open fact in-place without flashing "Loading..."!
      if (live && !append) {
        const expandedFact = state.factExpandedId
          ? state.facts.find((x) => x.id === state.factExpandedId)
          : null;
        const openKey = expandedFact ? factHistoryKey(expandedFact) : null;
        const freshByKey = new Map(state.facts.map((x) => [factHistoryKey(x), x]));
        for (const [k, entry] of [...state.factHistoryCache.entries()]) {
          const cur = freshByKey.get(k);
          const cachedTop = entry && entry.rows && entry.rows[0];
          const unchanged = cur && cachedTop
            && cachedTop.id === cur.id
            && entry.rows.length === Number(cur.history_count || 1);
          if (!unchanged) {
            if (k === openKey && expandedFact && Number(expandedFact.history_count || 1) > 1) {
              ensureFactHistory(expandedFact, { forceRefresh: true });
            } else {
              state.factHistoryCache.delete(k);
            }
          }
        }
      }
      renderFacts({ animateNew: Boolean(animate) && !append, force: true });
    } catch (err) {
      state.factsLoadingMore = false;
      if (seq === factSeq) {
        if (append) renderFacts({ force: true });
        if (!live) throw err;
      }
    }
  }

  function syncFactLedgerToolbar() {
    const retBtn = $('btn-fact-retired');
    if (retBtn) {
      retBtn.classList.toggle('active', Boolean(state.includeRetiredFacts));
      retBtn.setAttribute('aria-pressed', String(Boolean(state.includeRetiredFacts)));
    }
    const expBtn = $('btn-fact-expand-all');
    if (expBtn) {
      expBtn.classList.toggle('active', Boolean(state.factExpandAll));
      expBtn.textContent = state.factExpandAll ? 'TOP 5 ONLY' : 'EXPAND ALL';
    }
    const seg = $('fact-scope-seg');
    if (seg) {
      seg.querySelectorAll('.fact-seg-btn').forEach((b) => {
        const active = b.dataset.scope === state.factScopeFilter;
        b.classList.toggle('active', active);
        b.setAttribute('aria-pressed', String(active));
      });
    }
    const inp = $('fact-filter-input');
    if (inp && inp.value !== state.factFilterQuery) inp.value = state.factFilterQuery;
    const clr = $('btn-fact-filter-clear');
    if (clr) clr.classList.toggle('hidden', !state.factFilterQuery);
  }

  let factToolbarWired = false;
  function mountRetiredToggle() {
    syncFactLedgerToolbar();
    if (factToolbarWired) return;
    factToolbarWired = true;
    const retBtn = $('btn-fact-retired');
    if (retBtn) {
      retBtn.addEventListener('click', () => {
        state.includeRetiredFacts = !state.includeRetiredFacts;
        state.pinnedFact = null;
        syncFactLedgerToolbar();
        loadFacts().catch(reportFault('FACT LOAD FAILED'));
      });
    }
    const expBtn = $('btn-fact-expand-all');
    if (expBtn) {
      expBtn.addEventListener('click', () => {
        state.factExpandAll = !state.factExpandAll;
        state.factCollapsedOverrides.clear();
        syncFactLedgerToolbar();
        renderFacts({ force: true });
      });
    }
    const seg = $('fact-scope-seg');
    if (seg) {
      seg.querySelectorAll('.fact-seg-btn').forEach((b) => {
        b.addEventListener('click', () => {
          state.factScopeFilter = b.dataset.scope || 'all';
          syncFactLedgerToolbar();
          renderFacts({ force: true });
        });
      });
    }
    const inp = $('fact-filter-input');
    const clr = $('btn-fact-filter-clear');
    if (inp) {
      inp.addEventListener('input', () => {
        state.factFilterQuery = inp.value;
        syncFactLedgerToolbar();
        renderFacts({ force: true });
      });
    }
    if (clr) {
      clr.addEventListener('click', () => {
        state.factFilterQuery = '';
        syncFactLedgerToolbar();
        renderFacts({ force: true });
        if (inp) inp.focus({ preventScroll: true });
      });
    }
  }

  function factHistoryKey(f) {
    return `${f.subject}\0${f.predicate}\0${f.scope || 'group'}`;
  }

  async function ensureFactHistory(f, { forceRefresh = false } = {}) {
    const key = factHistoryKey(f);
    const cur = state.factHistoryCache.get(key);
    if (!forceRefresh && cur && (cur.loading || cur.rows)) return;
    if (cur && cur.loading) return;
    const prevRows = cur && cur.rows ? cur.rows : null;
    // Keep existing rows visible during background refresh (zero "Loading..." flicker!)
    state.factHistoryCache.set(key, { loading: !prevRows, rows: prevRows, error: null });
    if (!prevRows) renderFacts({ force: true });
    try {
      const rows = await invoke('get_fact_history', {
        subject: f.subject,
        predicate: f.predicate,
        scope: f.scope || null,
      });
      state.factHistoryCache.set(key, { loading: false, rows: rows || [], error: null });
    } catch (err) {
      state.factHistoryCache.set(key, { loading: false, rows: prevRows, error: prevRows ? null : errText(err) });
    }
    renderFacts({ force: true });
  }

  function fmtFactShortDate(iso) {
    if (!iso) return '';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return String(iso).slice(0, 10);
    return d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
  }

  function renderFactValueRich(text) {
    const frag = document.createDocumentFragment();
    const s = String(text || '');
    // Safe DOM-only inline highlight for backticks, semver tags, and 7+ hex commit hashes
    const re = /`([^`\n]+)`|(\bv\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?\b)|(\b[0-9a-f]{7,12}\b)/g;
    let last = 0;
    let m;
    while ((m = re.exec(s)) !== null) {
      if (m.index > last) frag.appendChild(document.createTextNode(s.slice(last, m.index)));
      const codeText = m[1] || m[2] || m[3];
      frag.appendChild(el('code', '', codeText));
      last = m.index + m[0].length;
    }
    if (last < s.length) frag.appendChild(document.createTextNode(s.slice(last)));
    return frag;
  }

  // Word-level LCS diff between an older revision and a newer revision (pure safe DOM nodes)
  function renderWordDiffFragment(prevText, nextText) {
    const frag = document.createDocumentFragment();
    const a = String(prevText || '').split(/(\s+)/).filter((t) => t.length > 0);
    const b = String(nextText || '').split(/(\s+)/).filter((t) => t.length > 0);
    // Guard against huge O(n*m) tables on massive blobs
    if (a.length * b.length > 65000) {
      frag.appendChild(document.createTextNode(String(nextText || '')));
      return frag;
    }
    const n = a.length;
    const m = b.length;
    const dp = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
    for (let i = n - 1; i >= 0; i -= 1) {
      for (let j = m - 1; j >= 0; j -= 1) {
        dp[i][j] = a[i] === b[j]
          ? dp[i + 1][j + 1] + 1
          : Math.max(dp[i + 1][j], dp[i][j + 1]);
      }
    }
    const ops = [];
    let i = 0;
    let j = 0;
    while (i < n && j < m) {
      if (a[i] === b[j]) { ops.push(['eq', a[i]]); i += 1; j += 1; }
      else if (dp[i + 1][j] >= dp[i][j + 1]) { ops.push(['del', a[i]]); i += 1; }
      else { ops.push(['add', b[j]]); j += 1; }
    }
    while (i < n) { ops.push(['del', a[i]]); i += 1; }
    while (j < m) { ops.push(['add', b[j]]); j += 1; }

    // Coalesce adjacent runs of the same op for crisp pills
    let idx = 0;
    while (idx < ops.length) {
      const kind = ops[idx][0];
      let chunk = ops[idx][1];
      idx += 1;
      while (idx < ops.length && ops[idx][0] === kind) {
        chunk += ops[idx][1];
        idx += 1;
      }
      if (kind === 'eq' || /^\s+$/.test(chunk)) {
        frag.appendChild(document.createTextNode(chunk));
      } else {
        frag.appendChild(el('span', kind === 'add' ? 'fact-diff-add' : 'fact-diff-del', chunk));
      }
    }
    return frag;
  }

  async function openFactSourceEpisode(epId, btn) {
    if (!epId) return;
    if (btn) btn.disabled = true;
    try {
      await openReaderHit({ kind: 'episode', id: epId, title: epId, author_agent: null }, () => true);
    } catch (err) {
      reportFault('OPEN SOURCE EPISODE FAILED')(err);
    } finally {
      if (btn) btn.disabled = false;
    }
  }

  function makeFactScopePill(scope) {
    const sc = String(scope || 'group').toLowerCase();
    const cls = sc === 'group' ? ' group' : sc === 'user' ? ' user' : '';
    const label = (sc === 'group' || sc === 'user') ? sc.toUpperCase() : displayNameFor(sc).toUpperCase();
    const pill = el('span', `fact-scope-pill${cls}`, label);
    if (sc !== 'group' && sc !== 'user') {
      pill.style.borderColor = colorFor(sc);
      pill.style.color = colorFor(sc);
      if (label.toLowerCase() !== sc) pill.title = `${displayNameFor(sc)} (${sc})`;
    }
    return pill;
  }

  function makeFactAuthorPill(authorAgent) {
    const aid = String(authorAgent || 'default').toLowerCase();
    const label = displayNameFor(aid);
    const pill = el('span', 'fact-author-pill');
    pill.appendChild(makeAgentAvatar(aid, { size: 15, cornerBadge: false }));
    const nm = el('span', '', label);
    nm.style.color = colorFor(aid);
    pill.appendChild(nm);
    pill.title = label.toLowerCase() !== aid ? `${label} (${aid})` : label;
    return pill;
  }

  function makeFactHitCard(hit) {
    const card = el('div', 'fact-card' + (/ retired$/.test(hit.meta || '') ? ' retired' : ''));
    card.dataset.id = hit.id;
    card.style.borderLeft = `4px solid ${colorFor(hit.author_agent)}`;
    const spo = el('div', 'fact-spo');
    spo.appendChild(el('span', 'fact-subj', hit.title));
    const meta = el('div', 'fact-meta-row');
    const ml = el('div', 'fact-meta-l');
    ml.append(el('span', 'link-pill', 'SEARCH'), ...privacyBadges(hit, { compact: true }), makeFactAuthorPill(hit.author_agent));
    const mr = el('div', 'fact-meta-r');
    mr.appendChild(stampEl(hit.occurred_at || hit.date, 'date', ''));
    meta.append(ml, mr);
    card.append(spo, el('div', 'fact-hit-body', hit.excerpt), meta);
    return card;
  }

  function factMatchesScope(f, scopeFilter) {
    if (!scopeFilter || scopeFilter === 'all') return true;
    const sc = String(f.scope || 'group').toLowerCase();
    if (scopeFilter === 'group') return sc === 'group';
    if (scopeFilter === 'user') return sc === 'user';
    if (scopeFilter === 'private') return sc !== 'group' && sc !== 'user';
    return true;
  }

  function makeFactDrawer(f) {
    const dr = el('div', 'fact-drawer');
    dr.dataset.drawerFor = f.id;

    const histCount = Number(f.history_count || 1);
    const cache = histCount > 1 ? state.factHistoryCache.get(factHistoryKey(f)) : null;
    const rows = cache && Array.isArray(cache.rows) && cache.rows.length ? cache.rows : null;
    const total = rows ? rows.length : histCount;

    let btnOlder = null;
    let btnNewer = null;
    let btnLatest = null;
    let verLbl = null;
    let statusEl = null;
    let plainBtn = null;
    let diffBtn = null;
    let range = null;

    if (histCount > 1) {
      const sBox = el('div', 'fact-scrub-box');
      const sTop = el('div', 'fact-scrub-top');
      const nav = el('div', 'fact-scrub-nav');

      btnOlder = el('button', 'core-rev-step', '‹');
      btnOlder.type = 'button';
      btnOlder.title = 'Older';
      verLbl = el('span', 'fact-scrub-ver', '');
      btnNewer = el('button', 'core-rev-step', '›');
      btnNewer.type = 'button';
      btnNewer.title = 'Newer';
      btnLatest = el('button', 'fact-act-btn hidden', 'LATEST');
      btnLatest.type = 'button';
      btnLatest.title = 'Jump to latest';
      nav.append(btnOlder, verLbl, btnNewer, btnLatest);

      const sMeta = el('div', 'fact-scrub-meta');
      statusEl = el('span', '', '');
      sMeta.appendChild(statusEl);

      const hSeg = el('div', 'fact-hist-seg');
      plainBtn = el('button', '', 'PLAIN');
      plainBtn.type = 'button';
      plainBtn.title = 'Plain text';
      diffBtn = el('button', '', 'DIFF');
      diffBtn.type = 'button';
      hSeg.append(plainBtn, diffBtn);

      sTop.append(nav, sMeta, hSeg);
      sBox.appendChild(sTop);

      if (rows && rows.length > 2) {
        const rail = el('div', 'fact-scrub-rail');
        const oldest = rows[rows.length - 1];
        const newest = rows[0];
        range = el('input', 'fact-scrub-range');
        range.type = 'range';
        range.min = '1';
        range.max = String(rows.length);
        range.step = '1';
        range.setAttribute('aria-label', `Scrub revision history for ${f.subject}.${f.predicate}`);
        range.addEventListener('click', (e) => e.stopPropagation());
        rail.append(
          el('span', '', `v1 ${fmtFactShortDate(oldest.valid_from)}`),
          range,
          el('span', '', `v${rows.length} ${fmtFactShortDate(newest.valid_from)}`)
        );
        sBox.appendChild(rail);
      }
      dr.appendChild(sBox);
    }

    const valEl = el('div', 'fact-drawer-val');
    const extrasHost = el('div', '');
    extrasHost.style.display = 'contents';
    const bar = el('div', 'fact-drawer-bar');
    dr.append(valEl, extrasHost, bar);

    const syncRevView = () => {
      const rawIdx = state.factRevIdx.get(f.id) || 0;
      const revIdx = rows ? Math.max(0, Math.min(rawIdx, rows.length - 1)) : 0;
      const shown = rows ? rows[revIdx] : f;
      const prior = rows && revIdx + 1 < rows.length ? rows[revIdx + 1] : null;
      const verNum = total - revIdx;
      const isLatest = revIdx === 0;

      if (verLbl) {
        verLbl.textContent = `v${verNum} / ${total}`;
        verLbl.classList.toggle('hist', !isLatest);
      }
      if (btnOlder) btnOlder.disabled = !rows || revIdx >= rows.length - 1;
      if (btnNewer) btnNewer.disabled = !rows || revIdx <= 0;
      if (btnLatest) btnLatest.classList.toggle('hidden', isLatest || !rows);
      if (range) {
        range.value = String(verNum);
        range.classList.toggle('hist', !isLatest);
      }
      if (statusEl) {
        if (!cache || cache.loading) {
          statusEl.className = 'mono-dim';
          statusEl.textContent = `Loading ${histCount} revisions…`;
        } else if (cache.error) {
          statusEl.className = 'mono-dim';
          statusEl.textContent = `History error: ${cache.error}`;
        } else {
          statusEl.className = '';
          statusEl.textContent = shown.is_active && isLatest
            ? `${fmtFactShortDate(shown.valid_from)} · CURRENT`
            : `${fmtFactShortDate(shown.valid_from)}${shown.valid_to ? ` → ${fmtFactShortDate(shown.valid_to)}` : ''}${shown.superseded_by ? ' · SUPERSEDED' : ' · RETIRED'}`;
        }
      }
      if (plainBtn && diffBtn) {
        const diffAllowed = Boolean(rows && prior);
        const effDiff = Boolean(state.factDiffMode && diffAllowed);
        plainBtn.classList.toggle('active', !effDiff);
        plainBtn.setAttribute('aria-pressed', String(!effDiff));
        diffBtn.classList.toggle('active', effDiff);
        diffBtn.setAttribute('aria-pressed', String(effDiff));
        diffBtn.disabled = !diffAllowed;
        diffBtn.setAttribute('data-tip', diffAllowed ? `Diff v${verNum} vs v${verNum - 1}` : 'Earliest revision');
      }

      clear(valEl);
      if (state.factDiffMode && prior) {
        valEl.appendChild(renderWordDiffFragment(prior.object, shown.object));
      } else {
        valEl.appendChild(renderFactValueRich(shown.object));
      }

      clear(extrasHost);
      if (shown.notes) {
        extrasHost.appendChild(el('div', 'fact-drawer-notes', shown.notes));
      }
      if (rigorBadges(shown).length || shown.evidence_basis) {
        const rrow = el('div', 'fact-rigor-row');
        rrow.append(...rigorBadges(shown));
        if (shown.evidence_basis) rrow.appendChild(el('span', 'tag-chip', `basis:${shown.evidence_basis}`));
        extrasHost.appendChild(rrow);
      }
      if (shown.evidence_ref || shown.rival_refutation || shown.reconsider_if) {
        const rdet = el('div', 'fact-rigor-detail');
        if (shown.evidence_ref) rdet.appendChild(el('div', '', `REF: ${shown.evidence_ref}`));
        if (shown.rival_refutation) rdet.appendChild(el('div', '', `RIVAL: ${shown.rival_refutation}`));
        if (shown.reconsider_if) rdet.appendChild(el('div', '', `RECONSIDER IF: ${shown.reconsider_if}`));
        extrasHost.appendChild(rdet);
      }

      clear(bar);
      const meta = el('div', 'fact-drawer-meta');
      meta.append(...privacyBadges(shown), makeFactScopePill(shown.scope), makeFactAuthorPill(shown.author_agent));
      if (shown.confidence < 1) meta.appendChild(el('span', 'fact-conf-pill', `${Math.round(shown.confidence * 100)}%`));
      const dateSpan = el('span', '');
      dateSpan.append(document.createTextNode('valid '), stampEl(shown.valid_from, 'date', ''));
      if (shown.valid_to) dateSpan.append(document.createTextNode(' → '), stampEl(shown.valid_to, 'date', ''));
      meta.appendChild(dateSpan);

      const acts = el('div', 'fact-drawer-acts');
      const copyBtn = el('button', 'fact-act-btn', 'COPY');
      copyBtn.type = 'button';
      copyBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        copyText(`${shown.subject}.${shown.predicate} = ${shown.object}`, 'Fact copied');
      });
      acts.appendChild(copyBtn);
      if (shown.source_episode_id) {
        const srcBtn = el('button', 'fact-act-btn', 'SOURCE EPISODE →');
        srcBtn.type = 'button';
        srcBtn.title = shown.source_episode_id;
        srcBtn.addEventListener('click', (e) => {
          e.stopPropagation();
          openFactSourceEpisode(shown.source_episode_id, srcBtn);
        });
        acts.appendChild(srcBtn);
      }
      bar.append(meta, acts);
    };

    if (btnOlder) {
      btnOlder.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!rows) return;
        const cur = state.factRevIdx.get(f.id) || 0;
        if (cur < rows.length - 1) { state.factRevIdx.set(f.id, cur + 1); syncRevView(); }
      });
    }
    if (btnNewer) {
      btnNewer.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!rows) return;
        const cur = state.factRevIdx.get(f.id) || 0;
        if (cur > 0) { state.factRevIdx.set(f.id, cur - 1); syncRevView(); }
      });
    }
    if (btnLatest) {
      btnLatest.addEventListener('click', (e) => {
        e.stopPropagation();
        state.factRevIdx.set(f.id, 0);
        syncRevView();
      });
    }
    if (plainBtn) {
      plainBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!state.factDiffMode) return;
        state.factDiffMode = false;
        syncRevView();
      });
    }
    if (diffBtn) {
      diffBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        if (state.factDiffMode || diffBtn.disabled) return;
        state.factDiffMode = true;
        syncRevView();
      });
    }
    if (range) {
      range.addEventListener('input', (e) => {
        e.stopPropagation();
        const chosenVer = Number(range.value);
        const nextIdx = Math.max(0, Math.min(rows.length - 1, rows.length - chosenVer));
        state.factRevIdx.set(f.id, nextIdx);
        syncRevView();
      });
    }

    syncRevView();
    return dr;
  }

  function renderFacts() {
    const host = $('fact-list');
    const keepScroll = host.scrollTop;
    syncFactLedgerToolbar();

    const pin = state.pinnedFact;
    const showPin = Boolean(pin && !state.facts.some((f) => f.id === pin.id));
    const q = state.factFilterQuery.trim();

    const filtered = state.facts.filter((f) => {
      if (!factMatchesScope(f, state.factScopeFilter)) return false;
      if (q && !matchesWords(searchable(`${f.subject} ${f.predicate} ${f.object} ${f.notes || ''} ${f.author_agent || ''}`), q)) {
        return false;
      }
      return true;
    });

    // Group by subject (case-insensitive), sorted by most recently updated subject first
    const groupsMap = new Map();
    filtered.forEach((f) => {
      const key = String(f.subject || 'other').trim().toLowerCase() || 'other';
      let g = groupsMap.get(key);
      if (!g) {
        g = { key, label: f.subject || 'other', latest: f.valid_from || '', facts: [] };
        groupsMap.set(key, g);
      }
      if ((f.valid_from || '') > g.latest) g.latest = f.valid_from || '';
      g.facts.push(f);
    });

    const groups = [...groupsMap.values()].sort((a, b) => {
      if (b.latest !== a.latest) return b.latest.localeCompare(a.latest);
      if (b.facts.length !== a.facts.length) return b.facts.length - a.facts.length;
      return a.label.localeCompare(b.label);
    });
    groups.forEach((g) => {
      g.facts.sort((a, b) => {
        if (a.is_active !== b.is_active) return a.is_active ? -1 : 1;
        if ((b.valid_from || '') !== (a.valid_from || '')) return (b.valid_from || '').localeCompare(a.valid_from || '');
        return (a.predicate || '').localeCompare(b.predicate || '');
      });
    });

    const metaEl = $('fact-ledger-meta');
    if (metaEl) {
      clear(metaEl);
      if (filtered.length) {
        metaEl.classList.remove('hidden');
        metaEl.append(
          el('span', 'fact-meta-num', fmtNum(filtered.length)),
          el('span', 'fact-meta-lbl', filtered.length === 1 ? 'FACT' : 'FACTS'),
          el('span', 'fact-meta-sep', '/'),
          el('span', 'fact-meta-num', fmtNum(groups.length)),
          el('span', 'fact-meta-lbl', groups.length === 1 ? 'ENTITY' : 'ENTITIES')
        );
      } else if (state.facts.length) {
        metaEl.classList.remove('hidden');
        metaEl.append(el('span', 'fact-meta-lbl', '0 MATCHING'));
      } else {
        metaEl.classList.add('hidden');
      }
    }

    clear(host);

    if (showPin) {
      const pinCard = makeFactHitCard(pin);
      host.appendChild(pinCard);
    }

    if (!showPin && !groups.length) {
      const msg = state.facts.length
        ? 'No facts match the current scope or filter.'
        : 'No facts recorded yet.';
      host.appendChild(el('div', 'empty-state', msg));
      return;
    }

    groups.forEach((grp, idx) => {
      const isOpen = q
        ? true
        : state.factCollapsedOverrides.has(grp.key)
          ? state.factCollapsedOverrides.get(grp.key)
          : (state.factExpandAll || idx < FACT_DEFAULT_OPEN_SUBJECTS);

      const hd = el('button', 'fact-subj-hd');
      hd.type = 'button';
      hd.setAttribute('aria-expanded', String(isOpen));
      const left = el('span', 'fact-subj-l');
      left.append(
        el('span', 'fact-subj-chev', isOpen ? '▾' : '▸'),
        el('span', 'fact-subj-name', grp.label.toUpperCase())
      );
      const rightMeta = el(
        'span',
        'fact-subj-meta',
        `${grp.facts.length} fact${grp.facts.length === 1 ? '' : 's'}${grp.latest ? ` · ${fmtFactShortDate(grp.latest)}` : ''}`
      );
      hd.append(left, rightMeta);
      hd.addEventListener('click', () => {
        state.factCollapsedOverrides.set(grp.key, !isOpen);
        renderFacts();
      });
      host.appendChild(hd);
      if (!isOpen) return;

      grp.facts.forEach((f) => {
        const expanded = state.factExpandedId === f.id;
        const row = el('div', 'fact-row' + (expanded ? ' open' : '') + (f.is_active ? '' : ' retired'));
        row.dataset.id = f.id;
        row.tabIndex = 0;
        row.setAttribute('role', 'button');
        row.setAttribute('aria-expanded', String(expanded));

        const predEl = el('span', 'fact-row-pred', f.predicate);
        predEl.title = `${f.subject}.${f.predicate}`;
        const valEl = el('span', 'fact-row-val', f.object);

        const right = el('span', 'fact-row-right');
        const hCount = Number(f.history_count || 1);
        if (hCount > 1) {
          const vp = el('span', 'fact-ver-pill', `v${hCount}`);
          vp.title = `${hCount} revisions`;
          right.appendChild(vp);
        }
        const sc = String(f.scope || 'group').toLowerCase();
        if (!f.is_active) {
          right.appendChild(el('span', 'fact-scope-mini ret', 'RETIRED'));
        }
        if (sc !== 'group' && sc !== 'user') {
          right.append(...privacyBadges(f, { compact: true }));
        } else if (sc === 'user' && f.is_active) {
          right.appendChild(el('span', 'fact-scope-mini user', 'USER'));
        }
        right.appendChild(makeAgentAvatar(f.author_agent, { size: 16, cornerBadge: false }));
        const dt = el('span', 'fact-row-date', fmtFactShortDate(f.valid_from));
        if (f.valid_from) dt.title = fmtStamp(f.valid_from, 'full') || f.valid_from;
        right.appendChild(dt);

        row.append(predEl, valEl, right);
        const toggleRow = () => {
          state.factExpandedId = expanded ? null : f.id;
          if (!expanded && Number(f.history_count || 1) > 1) {
            ensureFactHistory(f);
          } else {
            renderFacts();
          }
        };
        row.addEventListener('click', toggleRow);
        row.addEventListener('keydown', (e) => {
          if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); toggleRow(); }
        });
        host.appendChild(row);

        if (expanded) {
          host.appendChild(makeFactDrawer(f));
        }
      });
    });

    if (state.factsHasMore) {
      const wrap = el('div', 'load-more-wrap');
      const btn = el(
        'button',
        'load-more-btn',
        state.factsLoadingMore ? 'LOADING MORE…' : `LOAD MORE FACTS · ${fmtNum(state.facts.length)} LOADED`
      );
      btn.type = 'button';
      btn.disabled = state.factsLoadingMore;
      btn.addEventListener('click', () => loadFacts({ append: true }).catch(reportFault('FACT LOAD FAILED')));
      wrap.appendChild(btn);
      host.appendChild(wrap);
    }

    host.scrollTop = keepScroll;
  }

  function renderOpsConsoleHost(host, entry, onClose) {
    clear(host);
    if (!entry) { host.classList.add('hidden'); return; }
    host.classList.remove('hidden', 'fault', 'ok');
    if (entry.tone) host.classList.add(entry.tone);
    const head = el('div', 'ops-console-head');
    head.appendChild(el('span', 'mono-strong', entry.title));
    const acts = el('div', 'reader-actions');
    const copyBtn = el('button', 'mini-btn', 'COPY');
    copyBtn.type = 'button';
    copyBtn.addEventListener('click', () => copyText(entry.body || '', entry.title));
    const closeBtn = el('button', 'mini-btn', 'CLOSE');
    closeBtn.type = 'button';
    closeBtn.addEventListener('click', onClose);
    acts.append(copyBtn, closeBtn);
    head.appendChild(acts);
    const body = el('pre', 'ops-console-body');
    if (entry.isDiff) {
      String(entry.body || '').split('\n').forEach((line) => {
        const cls = line.startsWith('-') ? 'fdiff-del'
          : line.startsWith('+') ? 'fdiff-add'
            : (line.startsWith('===') || line.startsWith('---') || line.startsWith('@@')) ? 'fdiff-hdr' : '';
        body.appendChild(el('span', cls, line + '\n'));
      });
    } else {
      body.textContent = entry.body || '';
    }
    host.append(head, body);
  }

  // ---- OPS & VISUAL MCP WIZARD ----
  const SYSTEM_SCOPES = {
    raw_index: { label: 'RAW TRANSCRIPTS', desc: 'Tamper-evident chain over raw_index turns (scope: raw_index)' },
    group:     { label: 'GROUP CORE', desc: 'Tamper-evident chain over group core & shared facts (scope: group)' },
    user:      { label: 'USER PROFILE', desc: 'Tamper-evident chain over user profile & user facts (scope: user)' },
  };

  function parseFaultedScopes(vr) {
    const out = new Set();
    if (!vr || vr.ok) return out;
    (vr.anomalies || []).forEach((entry) => {
      if (!entry) return;
      if (typeof entry === 'object' && entry.scope) {
        out.add(String(entry.scope).toLowerCase());
        return;
      }
      const s = String(entry).trim();
      try {
        const parsed = JSON.parse(s);
        if (parsed && typeof parsed === 'object' && parsed.scope) {
          out.add(String(parsed.scope).toLowerCase());
          return;
        }
      } catch (_) { /* non-JSON anomaly line */ }
      const m = s.match(/^(?:scope[:=\s]+)?([a-z0-9_-]+)\s*[:|]/i);
      if (m) out.add(m[1].toLowerCase());
    });
    return out;
  }

  // Disabled for v1.5.0; deferred redesign tracked in GBMilady/kiroku#46.
  const ENABLE_HERO_INTEGRITY_CARD = false;
  let lastHeroChainSig = '';
  let lastHeroBadgeSig = '';
  function renderHeroChainHealth() {
    if (!ENABLE_HERO_INTEGRITY_CARD) return;
    const ov = state.overview;
    const track = $('hero-chain-track');
    const okEl = $('hero-chain-ok');
    const faultEl = $('hero-chain-fault');
    const lEl = $('hero-seal-foot-l');
    const rEl = $('db-meta');
    if (!ov || !track || !okEl || !faultEl || !lEl || !rEl) return;

    const total = Number(ov.chain_scopes || 0);
    const sealed = total > 0;
    const head = sealed ? (ov.latest_chain_head || '—') : '—';
    const verifying = Boolean(state.verifyingChain);
    const vr = state.verifyResult;
    const faultedScopes = parseFaultedScopes(vr);
    const faultScopeCount = vr && !vr.ok
      ? Math.max(1, Math.min(total, faultedScopes.size || Number(vr.anomaly_count || 1)))
      : 0;
    const vrKey = vr ? `${vr.ok ? 'ok' : 'fault'}:${vr.scopes_verified}:${vr.anomaly_count}:${faultScopeCount}` : 'none';
    const sig = `${total}|${head}|${ov.db_size_mb}|${verifying ? 1 : 0}|${vrKey}`;
    if (sig === lastHeroChainSig) return;
    lastHeroChainSig = sig;

    track.classList.toggle('busy', sealed && verifying);
    track.classList.toggle('sealed', sealed && !vr && !verifying);

    // Keep existing ok/fault geometry steady while verifying (never collapse 100% -> 0% -> 100% on live ticks!)
    if (!sealed) {
      okEl.style.width = '0%';
      faultEl.style.width = '0%';
      faultEl.classList.remove('has-fault');
    } else if (vr) {
      if (vr.ok) {
        okEl.style.width = '100%';
        faultEl.style.width = '0%';
        faultEl.classList.remove('has-fault');
      } else {
        const faultPct = Math.min(100, (faultScopeCount / Math.max(1, total)) * 100);
        okEl.style.width = `${Math.max(0, 100 - faultPct).toFixed(2)}%`;
        faultEl.style.width = `${faultPct.toFixed(2)}%`;
        faultEl.classList.add('has-fault');
      }
    } else if (!verifying) {
      okEl.style.width = '100%';
      faultEl.style.width = '0%';
      faultEl.classList.remove('has-fault');
    }

    clear(lEl);
    if (!sealed) {
      lEl.append(document.createTextNode('0 SCOPES · '), el('span', 'sf-hi', '—'));
    } else if (verifying && !vr) {
      lEl.append(document.createTextNode(`${fmtNum(total)} ${total === 1 ? 'SCOPE' : 'SCOPES'} · `), el('span', 'sf-hi', head));
    } else if (vr && vr.ok) {
      const verified = Number(vr.scopes_verified || total);
      lEl.append(
        el('span', 'sf-ok', `${fmtNum(verified)} / ${fmtNum(total)} INTACT`),
        document.createTextNode(' · '),
        el('span', 'sf-hi', head)
      );
    } else if (vr && !vr.ok) {
      const k = Number(vr.anomaly_count || 1);
      lEl.append(
        el('span', 'sf-fault', `${fmtNum(k)} ${k === 1 ? 'ANOMALY' : 'ANOMALIES'}`),
        document.createTextNode(' · '),
        el('span', 'sf-hi', head)
      );
    } else {
      lEl.append(document.createTextNode(`${fmtNum(total)} ${total === 1 ? 'SCOPE' : 'SCOPES'} · `), el('span', 'sf-hi', head));
    }
    rEl.textContent = `${ov.db_size_mb} MB`;
  }

  function syncHeroChainBadge() {
    if (!ENABLE_HERO_INTEGRITY_CARD) return;
    const ov = state.overview;
    const badge = $('chain-badge');
    const txt = $('chain-badge-text');
    const card = $('btn-hero-chain');
    if (!ov || !badge || !txt) return;
    const sealed = ov.chain_scopes > 0;
    const algo = formatAlgoName(ov.latest_chain_algo || 'sha256');

    let nextTone = 'muted';
    let nextText = `SEALED · ${algo}`;
    let nextTitle = 'Stored seal head — automatic integrity check queued · Click to open 05 OPS & MCP';
    let cardFault = false;

    if (!sealed) {
      nextTone = 'muted';
      nextText = 'UNSEALED';
      nextTitle = 'No cryptographic seal heads recorded yet · Click to open 05 OPS & MCP';
    } else if (state.verifyingChain) {
      nextTone = 'busy';
      nextText = 'VERIFYING…';
      nextTitle = 'Verifying cryptographic seal chain…';
    } else if (state.verifyResult) {
      if (state.verifyResult.ok) {
        nextTone = 'ok';
        nextText = `VERIFIED · ${algo}`;
        nextTitle = `Verified intact across ${state.verifyResult.scopes_verified} scopes (${fmtStamp(state.verifyResult.checked_at, 'full')}) · Click to open 05 OPS & MCP`;
      } else {
        nextTone = 'fault';
        nextText = `TAMPER ALERT · ${state.verifyResult.anomaly_count}`;
        nextTitle = 'Cryptographic integrity anomaly detected! Click to inspect in 05 OPS & MCP.';
        cardFault = true;
      }
    }

    const badgeSig = `${nextTone}|${nextText}|${nextTitle}|${cardFault ? 1 : 0}`;
    if (badgeSig !== lastHeroBadgeSig) {
      lastHeroBadgeSig = badgeSig;
      badge.classList.toggle('ok', nextTone === 'ok');
      badge.classList.toggle('busy', nextTone === 'busy');
      badge.classList.toggle('fault', nextTone === 'fault');
      badge.classList.toggle('muted', nextTone === 'muted');
      txt.textContent = nextText;
      if (card) {
        card.classList.toggle('fault', cardFault);
        card.title = nextTitle;
      }
    }
    renderHeroChainHealth();
  }

  let lastAutoVerifyKey = '';
  let silentVerifyInFlight = false;
  function maybeAutoVerifyChain() {
    const ov = state.overview;
    if (!ov || ov.chain_scopes <= 0 || state.verifyingChain || silentVerifyInFlight) return;
    // Key off non-raw_index scope heads so raw_index turns don't trigger pointless skipRaw re-verifies,
    // while every agent/system write triggers an automatic silent integrity re-check!
    const nonRawHeads = ((state.ops && state.ops.integrity_heads) || [])
      .filter((h) => String(h.scope || '').toLowerCase() !== 'raw_index')
      .map((h) => `${h.scope}:${h.head_seq}:${h.head_hash}`)
      .sort()
      .join('|');
    const key = nonRawHeads || `${ov.chain_scopes}:${ov.latest_chain_head || ''}`;
    if (key === lastAutoVerifyKey && state.verifyResult) return;
    lastAutoVerifyKey = key;
    runChainVerify({ skipRaw: true, silent: true });
  }

  function shortHash(hex) {
    const s = String(hex || '');
    if (s.length <= 14) return s || '—';
    return `${s.slice(0, 8)}…${s.slice(-4)}`;
  }

  function renderBreakablePath(elTarget, display) {
    clear(elTarget);
    String(display || '—').split(/([\\/])/).forEach((part) => {
      if (!part) return;
      elTarget.appendChild(document.createTextNode(part));
      if (part === '/' || part === '\\') elTarget.appendChild(document.createElement('wbr'));
    });
  }

  function formatAlgoName(a) {
    const low = String(a || 'sha256').toLowerCase();
    if (low === 'sha256') return 'SHA-256';
    if (low === 'hmac-sha256' || low === 'hmac_sha256') return 'HMAC-SHA256';
    return low.toUpperCase();
  }

  let lastOpsLedgerStruct = '';
  let lastOpsDbDisp = '';
  function updateSealRowInPlace(row, h, isSys, algos, faultedScopes) {
    const key = (h.scope || '').toLowerCase();
    const hasFault = Boolean(faultedScopes && faultedScopes.has(key));
    const skippedRaw = Boolean(state.verifyResult && state.verifyResult.skip_raw && key === 'raw_index');
    row.classList.toggle('is-fault', hasFault);

    const seqEl = row.querySelector('.seal-seq');
    const nextSeq = `#${h.head_seq}`;
    if (seqEl && seqEl.textContent !== nextSeq) seqEl.textContent = nextSeq;

    const dot = row.querySelector('.seal-state-dot');
    if (dot) {
      const nextDot = state.verifyingChain
        ? 'busy'
        : state.verifyResult
          ? (hasFault || (!state.verifyResult.ok && (!faultedScopes || !faultedScopes.size))
            ? 'fault'
            : skippedRaw ? '' : 'ok')
          : '';
      dot.classList.toggle('busy', nextDot === 'busy');
      dot.classList.toggle('fault', nextDot === 'fault');
      dot.classList.toggle('ok', nextDot === 'ok');
      dot.title = nextDot === 'busy'
        ? 'Verifying…'
        : nextDot === 'fault'
          ? 'Integrity anomaly flagged'
          : nextDot === 'ok'
            ? 'Verified intact'
            : skippedRaw
              ? 'Skipped in fast check (run full verify in CLI to audit raw_index)'
              : 'Pending verification';
    }

    const hashBtn = row.querySelector('.seal-hash-btn');
    if (hashBtn) {
      hashBtn.dataset.fullHash = h.head_hash;
      hashBtn.title = h.head_hash;
      if (!hashBtn.classList.contains('copied')) {
        const sh = shortHash(h.head_hash);
        if (hashBtn.textContent !== sh) hashBtn.textContent = sh;
      }
    }

    const algoDiv = row.querySelector('.seal-algo-div');
    if (algoDiv) {
      const nextAlgo = formatAlgoName(h.algo);
      if (algoDiv.textContent !== nextAlgo) algoDiv.textContent = nextAlgo;
    }

    const queueCell = row.querySelector('.seal-queue-cell');
    if (queueCell && !isSys) {
      const ps = Number(h.pending_sessions || 0);
      const ue = Number(h.unconsolidated_episodes || 0);
      const qSig = `${ps}:${ue}`;
      if (queueCell.dataset.qSig !== qSig) {
        queueCell.dataset.qSig = qSig;
        clear(queueCell);
        if (ps > 0) {
          const chip = el('span', 'seal-q-chip');
          chip.title = `${ps} settled session${ps === 1 ? '' : 's'} awaiting review`;
          chip.append(document.createTextNode(`${ps} `), el('span', 'q-u', 'SESS'));
          queueCell.appendChild(chip);
        }
        if (ue > 0) {
          const chip = el('span', 'seal-q-chip ep');
          chip.title = `${ue} unconsolidated episode${ue === 1 ? '' : 's'}`;
          chip.append(document.createTextNode(`${ue} `), el('span', 'q-u', 'EP'));
          queueCell.appendChild(chip);
        }
        if (ps === 0 && ue === 0) {
          const idle = el('span', 'seal-q-idle', '—');
          idle.title = 'No pending reflection or consolidation backlog';
          queueCell.appendChild(idle);
        }
      }
    }

    const timeEl = row.querySelector('.seal-time');
    if (timeEl && timeEl.dataset.ts !== String(h.updated_at || '')) {
      timeEl.dataset.ts = String(h.updated_at || '');
      timeEl.textContent = fmtStamp(h.updated_at, 'short');
      timeEl.title = fmtStamp(h.updated_at, 'full');
    }
  }

  function renderOps({ live = false, force = false } = {}) {
    const ops = state.ops;
    if (!ops) return;
    const heads = ops.integrity_heads || [];
    const algos = [...new Set(heads.map((h) => formatAlgoName(h.algo)))];
    const primaryAlgo = algos.length === 1 ? algos[0] : algos.length > 1 ? 'MIXED ALGO' : 'SHA-256';
    const metaEl = $('ops-chain-meta');
    const nextMeta = `SCHEMA v${ops.schema_version} · ${primaryAlgo}`;
    if (metaEl && metaEl.textContent !== nextMeta) metaEl.textContent = nextMeta;

    // Inline Chain Integrity Status Strip
    const strip = $('chain-status-strip');
    const stripTxt = $('chain-status-text');
    const inspectBtn = $('btn-chain-inspect');
    if (strip && stripTxt) {
      const nextTone = state.verifyingChain
        ? 'busy'
        : state.verifyResult
          ? (state.verifyResult.ok ? 'ok' : 'fault')
          : '';
      strip.classList.toggle('ok', nextTone === 'ok');
      strip.classList.toggle('fault', nextTone === 'fault');
      strip.classList.toggle('busy', nextTone === 'busy');
      if (state.verifyingChain) {
        stripTxt.textContent = `Verifying ${heads.length} cryptographic seal scope${heads.length === 1 ? '' : 's'}…`;
        if (inspectBtn) inspectBtn.classList.add('hidden');
      } else if (state.verifyResult) {
        if (state.verifyResult.ok) {
          stripTxt.textContent = 'CHAIN VERIFIED';
          if (inspectBtn) inspectBtn.classList.add('hidden');
        } else {
          stripTxt.textContent = `TAMPER ALERT · ${state.verifyResult.anomaly_count} ANOMAL${state.verifyResult.anomaly_count === 1 ? 'Y' : 'IES'} DETECTED`;
          if (inspectBtn) inspectBtn.classList.remove('hidden');
        }
      } else {
        stripTxt.textContent = heads.length ? `Auto-verification queued · ${heads.length} scopes` : 'No sealed scopes recorded yet';
        if (inspectBtn) inspectBtn.classList.add('hidden');
      }
    }

    // Hairline Tabular Ledger split into Agent Lineages vs System Stores (in-place keyed reconciliation, survives rank swaps!)
    const tbl = $('integrity-table');
    if (!heads.length) {
      if (lastOpsLedgerStruct !== 'empty' || force) {
        lastOpsLedgerStruct = 'empty';
        clear(tbl);
        tbl.appendChild(el('div', 'empty-state', 'No seal heads yet. The chain starts with the first sealed write.'));
      }
    } else {
      const agentHeads = [];
      const sysHeads = [];
      heads.forEach((h) => {
        const key = (h.scope || '').toLowerCase();
        if (SYSTEM_SCOPES[key]) sysHeads.push(h);
        else agentHeads.push(h);
      });

      const faultedScopes = parseFaultedScopes(state.verifyResult);
      // Key by SORTED scope set + avatar sigs so head_seq rank swaps reorder rows in place without nuking COPIED ✓!
      const structKey = `${agentHeads.map((h) => `${h.scope}:${avatarSigFor(h.scope)}`).sort().join(',')}|${sysHeads.map((h) => `${h.scope}:${avatarSigFor(h.scope)}`).sort().join(',')}|${algos.length > 1 ? 'm' : 's'}|${state.theme}`;

      if (!force && structKey === lastOpsLedgerStruct && tbl.querySelector('.seal-row')) {
        const byScope = new Map();
        tbl.querySelectorAll('.seal-row[data-scope]').forEach((n) => byScope.set(n.dataset.scope, n));
        const sysHdr = tbl.querySelector('.ledger-cols[data-sec="sys"]');
        agentHeads.forEach((h) => {
          const row = byScope.get(h.scope);
          if (row) {
            updateSealRowInPlace(row, h, false, algos, faultedScopes);
            if (sysHdr) tbl.insertBefore(row, sysHdr);
            else tbl.appendChild(row);
          }
        });
        sysHeads.forEach((h) => {
          const row = byScope.get(h.scope);
          if (row) {
            updateSealRowInPlace(row, h, true, algos, faultedScopes);
            tbl.appendChild(row);
          }
        });
      } else {
        lastOpsLedgerStruct = structKey;
        const keepScroll = tbl.scrollTop;
        clear(tbl);

        const appendRow = (h, isSys) => {
          const key = (h.scope || '').toLowerCase();
          const sysMeta = SYSTEM_SCOPES[key];
          const row = el('div', `seal-row${isSys ? ' is-sys' : ''}`);
          row.dataset.scope = h.scope;

          const scCell = el('span', 'seal-scope-cell');
          if (isSys) {
            scCell.appendChild(makeAgentAvatar(h.scope, { size: 18 }));
            const nameEl = el('span', 'seal-scope-name', sysMeta.label);
            nameEl.style.color = 'var(--text)';
            nameEl.title = sysMeta.desc;
            scCell.appendChild(nameEl);
          } else {
            scCell.appendChild(makeAgentAvatar(h.scope, { size: 18 }));
            const scLbl = displayNameFor(h.scope);
            const nameEl = el('span', 'seal-scope-name', scLbl.toUpperCase());
            nameEl.style.color = colorFor(h.scope);
            if (scLbl.toLowerCase() !== String(h.scope || '').toLowerCase()) nameEl.title = `${scLbl} (${h.scope})`;
            scCell.appendChild(nameEl);
          }

          const seqEl = el('span', 'seal-seq col-r', `#${h.head_seq}`);

          const hashCell = el('span', 'seal-hash-cell');
          const dot = el('span', 'seal-state-dot');
          const hashBtn = el('button', 'seal-hash-btn', shortHash(h.head_hash));
          hashBtn.type = 'button';
          hashBtn.dataset.fullHash = h.head_hash;
          hashBtn.addEventListener('click', () => {
            const full = hashBtn.dataset.fullHash || h.head_hash;
            copyText(full, `${h.scope.toUpperCase()} SEAL HASH`);
            hashBtn.textContent = 'COPIED ✓';
            hashBtn.classList.add('copied');
            clearTimeout(hashBtn._copyTimer);
            hashBtn._copyTimer = setTimeout(() => {
              hashBtn.textContent = shortHash(hashBtn.dataset.fullHash || full);
              hashBtn.classList.remove('copied');
            }, 1100);
          });
          hashCell.append(dot, hashBtn);
          if (algos.length > 1) {
            hashCell.appendChild(el('span', 'seal-algo-div', formatAlgoName(h.algo)));
          }

          const queueCell = el('span', 'seal-queue-cell');
          const timeEl = stampEl(h.updated_at, 'short', 'seal-time col-r');
          row.append(scCell, seqEl, hashCell, queueCell, timeEl);
          updateSealRowInPlace(row, h, isSys, algos, faultedScopes);
          tbl.appendChild(row);
        };

        if (agentHeads.length) {
          const hdr = el('div', 'ledger-cols sticky-top');
          hdr.dataset.sec = 'agents';
          hdr.append(
            el('span', 'ledger-sec-lbl', `AGENT LINEAGES · ${agentHeads.length}`),
            el('span', 'col-r', 'SEQ'),
            el('span', null, 'HEAD HASH'),
            el('span', null, 'PENDING QUEUE'),
            el('span', 'col-r', 'LAST SEALED')
          );
          tbl.appendChild(hdr);
          agentHeads.forEach((h) => appendRow(h, false));
        }
        if (sysHeads.length) {
          const hdr = el('div', `ledger-cols${agentHeads.length ? '' : ' sticky-top'}`);
          hdr.dataset.sec = 'sys';
          hdr.append(
            el('span', 'ledger-sec-lbl', 'SYSTEM STORES'),
            el('span', 'col-r', 'SEQ'),
            el('span', null, 'HEAD HASH'),
            el('span', null, ''),
            el('span', 'col-r', 'LAST SEALED')
          );
          tbl.appendChild(hdr);
          sysHeads.forEach((h) => appendRow(h, true));
        }
        tbl.scrollTop = keepScroll;
      }
    }

    // Bottom Zone: Daemon Lifecycle Buttons, Reflection Backlog Summary & Database Path
    const daemonOnline = Boolean(ops.daemon_socket_present);
    const bStart = $('btn-ops-daemon-start');
    const bRestart = $('btn-ops-daemon-restart');
    const bStop = $('btn-ops-daemon-stop');
    if (bStart) { bStart.classList.toggle('hidden', daemonOnline); bStart.disabled = state.daemonBusy; }
    if (bRestart) { bRestart.classList.toggle('hidden', !daemonOnline); bRestart.disabled = state.daemonBusy; }
    if (bStop) { bStop.classList.toggle('hidden', !daemonOnline); bStop.disabled = state.daemonBusy; }

    const backlogEl = $('ops-backlog-summary');
    if (backlogEl) {
      const ps = Number(ops.pending_sessions_hint || 0);
      const ue = Number(ops.unconsolidated_episodes_hint || 0);
      backlogEl.classList.toggle('has-pending', ps > 0 || ue > 0);
      const nextBacklog = (ps > 0 || ue > 0)
        ? `${fmtNum(ps)} settled · ${fmtNum(ue)} unconsolidated`
        : 'All queues clear';
      if (backlogEl.textContent !== nextBacklog) backlogEl.textContent = nextBacklog;
    }

    const rawDb = state.overview ? state.overview.db_path : '';
    const dbDisp = formatConfigPathDisplay(rawDb, ops.db_path_display || '');
    const dbK = $('ops-db-k');
    const nextDbK = state.overview ? `DATABASE PATH · ${state.overview.db_size_mb} MB` : 'DATABASE PATH';
    if (dbK && dbK.textContent !== nextDbK) dbK.textContent = nextDbK;
    const dbLbl = $('ops-db-label');
    if (dbLbl && (dbDisp !== lastOpsDbDisp || force)) {
      lastOpsDbDisp = dbDisp;
      renderBreakablePath(dbLbl, dbDisp);
    }
    const dbBtn = $('btn-ops-db-path');
    if (dbBtn) {
      dbBtn.disabled = !rawDb;
      dbBtn.title = rawDb || '';
    }

    renderHarnessWizard({ force });
  }

  // ---- PRETTY STRUCTURED DIAGNOSTIC REPORT MODAL (DOCTOR / SLEEP / FORENSIC DIFF) ----
  const reportOpen = () => !$('report-backdrop').classList.contains('hidden');
  function closeReportModal() { $('report-backdrop').classList.add('hidden'); }

  function renderDoctorPretty(rawText) {
    let data = null;
    try { data = JSON.parse(rawText); } catch (_) { /* fallback to plain text */ }
    if (!data || typeof data !== 'object') {
      return el('pre', 'ops-console-body', rawText || 'No output.');
    }
    const grid = el('div', 'diag-grid');

    // 1. Database & Embeddings
    const db = data.database || {};
    const cnt = db.counts || {};
    const miss = db.missing_embeddings || {};
    const totalMiss = Object.values(miss).reduce((a, b) => a + (Number(b) || 0), 0);
    const cDb = el('div', 'diag-card');
    cDb.appendChild(el('div', 'diag-card-title', 'DATABASE & EMBEDDINGS'));
    const kvDb = el('div', 'diag-kv');
    [
      ['INTEGRITY', db.integrity_check || 'ok'],
      ['SCHEMA', `v${db.schema_version || db.binary_supports_schema || '?'}`],
      ['MEMORY', `${fmtNum(cnt.episodes_active || 0)} ep · ${fmtNum(cnt.chapters_active || 0)} ch · ${fmtNum(cnt.facts_active || 0)} facts`],
      ['RAW TURNS', fmtNum(cnt.raw_index_turns || 0)],
      ['EMBEDDINGS', `${fmtNum(cnt.embeddings || 0)} (${totalMiss === 0 ? '100% indexed' : `${fmtNum(totalMiss)} pending`})`],
    ].forEach(([k, v]) => kvDb.append(el('span', 'meta-k', k), el('span', '', v)));
    cDb.appendChild(kvDb);
    grid.appendChild(cDb);

    // 2. Daemon & Workers
    const dm = data.daemon || {};
    const cDm = el('div', 'diag-card');
    cDm.appendChild(el('div', 'diag-card-title', 'DAEMON & WORKERS'));
    const kvDm = el('div', 'diag-kv');
    [
      ['STATUS', dm.alive ? `ONLINE (PID ${dm.pid || '?'})` : 'OFFLINE'],
      ['SOCKET', dm.socket_mode ? `mode ${dm.socket_mode}` : '—'],
      ['WATCHER', dm.watcher_enabled ? `every ${dm.watcher_interval_secs || 60}s` : 'OFF'],
      ['SLEEP', dm.sleep_enabled ? `every ${dm.sleep_interval_hours || 12}h · ${(dm.sleep_agents || []).length} agents` : 'OFF'],
      ['HTTP MCP', dm.http && dm.http.enabled ? `${dm.http.bind} (${dm.http.alive ? 'live' : 'stopped'})` : 'OFF'],
    ].forEach(([k, v]) => kvDm.append(el('span', 'meta-k', k), el('span', '', v)));
    cDm.appendChild(kvDm);
    grid.appendChild(cDm);

    // 3. 3-2-1 Backups & Offsite Vault
    const bk = data.backups || {};
    const chron = bk.chronicle || {};
    const vaults = bk.offsite_vault || {};
    const cBk = el('div', 'diag-card span-2');
    cBk.appendChild(el('div', 'diag-card-title', '3-2-1 BACKUPS & OFFSITE VAULT'));
    const bPills = el('div', 'diag-pills');
    Object.entries(chron).forEach(([p, info]) => {
      const ok = info.currently_mounted && info.last_status === 'ok';
      const label = p.split('/').filter(Boolean).slice(-2).join('/');
      const pill = el('span', `diag-pill ${ok ? 'ok' : 'warn'}`, `${label} · ${ok ? 'OK ✓' : (info.currently_mounted ? info.last_status || 'WARN' : 'UNMOUNTED')}`);
      pill.title = `${p} · last: ${info.last_success_at || 'never'}`;
      bPills.appendChild(pill);
    });
    Object.entries(vaults).forEach(([p, info]) => {
      const ok = info.last_status === 'ok';
      const pill = el('span', `diag-pill ${ok ? 'ok' : 'warn'}`, `vault ${info.last_commit ? `#${info.last_commit}` : ''} · ${ok ? 'OK ✓' : 'WARN'}`);
      pill.title = `${p} · last: ${info.last_success_at || 'never'}`;
      bPills.appendChild(pill);
    });
    if (!bPills.childNodes.length) bPills.appendChild(el('span', 'mono-dim', 'No backup destinations configured.'));
    cBk.appendChild(bPills);
    grid.appendChild(cBk);

    // 4. Last Sleep Results (if any)
    const sl = dm.sleep_last_state && dm.sleep_last_state.results;
    if (Array.isArray(sl) && sl.length) {
      const cSl = el('div', 'diag-card span-2');
      cSl.appendChild(el('div', 'diag-card-title', `LAST SLEEP CYCLE · ${dm.sleep_last_state.last_run_at ? fmtStamp(dm.sleep_last_state.last_run_at, 'full') : ''}`));
      const sPills = el('div', 'diag-pills');
      sl.forEach((r) => {
        const cls = r.status === 'ok' ? 'ok' : r.status === 'skipped_idle' ? 'muted' : 'err';
        const stTxt = r.status === 'ok' ? 'OK ✓' : r.status === 'skipped_idle' ? 'IDLE' : (r.status || 'ERR').toUpperCase();
        const p = el('span', `diag-pill ${cls}`);
        p.append(makeAgentAvatar(r.agent_id, { size: 16 }), el('span', '', `${(r.agent_id || '').toUpperCase()} · ${stTxt}`));
        if (r.log_file) p.title = r.log_file;
        sPills.appendChild(p);
      });
      cSl.appendChild(sPills);
      grid.appendChild(cSl);
    }

    // 5. Harness Sync & Transcript Sources
    const ts = data.transcript_sources || {};
    const cSrc = el('div', 'diag-card span-2');
    cSrc.appendChild(el('div', 'diag-card-title', 'TRANSCRIPT SOURCES'));
    const srcPills = el('div', 'diag-pills');
    Object.entries(ts).forEach(([k, v]) => {
      if (k === 'extra_dirs') return;
      const found = Boolean(v && (v.exists || (Array.isArray(v.profiles) && v.profiles.some((p) => p.exists))));
      srcPills.appendChild(el('span', `diag-pill ${found ? 'ok' : 'muted'}`, `${k.replace(/_/g, ' ')} ${found ? '✓' : '—'}`));
    });
    cSrc.appendChild(srcPills);
    grid.appendChild(cSrc);

    // 6. Warnings (only if present)
    if (Array.isArray(data.warnings) && data.warnings.length) {
      const cW = el('div', 'diag-card span-2');
      cW.style.borderColor = 'var(--amber)';
      cW.appendChild(el('div', 'diag-card-title', 'WARNINGS'));
      data.warnings.forEach((w) => cW.appendChild(el('div', 'reconcile-detail', String(w))));
      grid.appendChild(cW);
    }
    return grid;
  }

  function renderSleepPretty(rawText) {
    let data = null;
    try { data = JSON.parse(rawText); } catch (_) { /* plain text output */ }
    if (!data || !Array.isArray(data.results)) {
      return el('pre', 'ops-console-body', rawText || 'No output.');
    }
    const list = el('div', 'reconcile-list');
    data.results.forEach((r) => {
      const st = r.status === 'ok' ? 'ok' : (r.status === 'skipped_idle' || r.status === 'dry_run') ? 'skipped' : 'error';
      const row = el('div', `reconcile-row ${st}`);
      const badge = st === 'ok' ? 'OK ✓' : r.status === 'dry_run' ? 'DRY RUN' : r.status === 'skipped_idle' ? 'IDLE' : 'ERROR';
      row.appendChild(el('span', `reconcile-badge ${st}`, badge));
      const right = el('div');
      const head = el('div', 'lbar-ident');
      const nm = el('span', 'mono-strong', displayNameFor(r.agent_id || 'agent').toUpperCase());
      nm.style.color = colorFor(r.agent_id);
      head.append(makeAgentAvatar(r.agent_id, { size: 18 }), nm, el('span', 'mono-dim', [r.harness, r.model, r.tool_policy].filter(Boolean).join(' · ')));
      right.appendChild(head);
      const detParts = [];
      if (r.pending_sessions !== undefined) detParts.push(`${r.pending_sessions} pending sessions`);
      if (r.unconsolidated_episodes !== undefined) detParts.push(`${r.unconsolidated_episodes} unconsolidated episodes`);
      if (r.command) detParts.push(Array.isArray(r.command) ? r.command.join(' ') : String(r.command));
      if (r.log_file) detParts.push(r.log_file);
      if (detParts.length) right.appendChild(el('div', 'reconcile-detail', detParts.join(' · ')));
      row.appendChild(right);
      list.appendChild(row);
    });
    return list;
  }

  function openReportModal({ title, badge, tone, rawText, contentNode, isDiff = false }) {
    closeActiveDropdown();
    closeCmdk();
    closeSpotlight();
    $('tray-popover').classList.add('hidden');
    $('report-modal-title').textContent = title;
    const bEl = $('report-modal-badge');
    bEl.textContent = badge || '';
    bEl.style.color = tone === 'fault' ? 'var(--orange)' : tone === 'ok' ? 'var(--emerald)' : 'var(--cyan)';

    const body = $('report-modal-body');
    const left = $('report-foot-left');
    const right = $('report-foot-actions');
    clear(body); clear(left); clear(right);

    if (contentNode) {
      body.appendChild(contentNode);
    } else if (isDiff) {
      const pre = el('pre', 'ops-console-body');
      pre.style.maxHeight = '440px';
      String(rawText || '').split('\n').forEach((line) => {
        const cls = line.startsWith('-') ? 'fdiff-del'
          : line.startsWith('+') ? 'fdiff-add'
            : (line.startsWith('===') || line.startsWith('---') || line.startsWith('@@')) ? 'fdiff-hdr' : '';
        pre.appendChild(el('span', cls, line + '\n'));
      });
      body.appendChild(pre);
    } else {
      const pre = el('pre', 'ops-console-body', rawText || '');
      pre.style.maxHeight = '440px';
      body.appendChild(pre);
    }

    if (rawText) {
      const copyBtn = el('button', 'mini-btn', 'COPY RAW');
      copyBtn.type = 'button';
      copyBtn.addEventListener('click', () => copyText(rawText, title));
      left.appendChild(copyBtn);
    }
    const closeBtn = el('button', 'inv-btn', 'CLOSE');
    closeBtn.type = 'button';
    closeBtn.addEventListener('click', closeReportModal);
    right.appendChild(closeBtn);

    $('report-backdrop').classList.remove('hidden');
  }

  function openTamperDiffModal(res) {
    if (!res) return;
    openReportModal({
      title: 'FORENSIC TAMPER DIFF (READ-ONLY)',
      badge: `${res.anomaly_count} ANOMAL${res.anomaly_count === 1 ? 'Y' : 'IES'}`,
      tone: 'fault',
      rawText: res.forensic_diff || (res.anomalies || []).join('\n') || 'Tamper detected; run `kiroku verify --forensic` in a terminal for full output.',
      isDiff: true,
    });
  }

  async function runChainVerify({ skipRaw = true, silent = false } = {}) {
    if (state.verifyingChain || silentVerifyInFlight) return;
    // On silent background re-verifies when we already have a verified state, keep badge/bar/dots completely steady
    // (no 100% -> 0% -> 100% bar bounce or VERIFYING… flash on every sealed write!).
    const quietReverify = Boolean(silent && state.verifyResult);
    const btn = $('btn-verify-chain');
    if (quietReverify) {
      silentVerifyInFlight = true;
    } else {
      state.verifyingChain = true;
      if (btn) { btn.disabled = true; btn.textContent = 'VERIFYING…'; }
      syncHeroChainBadge();
      if (state.view === 'ops') renderOps({ live: true });
    }
    try {
      const res = await invoke('run_chain_verify', { skipRaw });
      state.verifyResult = res;
      if (!res.ok) {
        if (!silent) openTamperDiffModal(res);
        showToast(`INTEGRITY ANOMALY: ${res.anomaly_count} issue(s) detected!`, true);
      } else if (!silent) {
        showToast(`Chain verified intact across ${res.scopes_verified} scopes ✓`);
      }
    } catch (err) {
      if (!silent) reportFault('CHAIN VERIFY FAILED')(err);
    } finally {
      silentVerifyInFlight = false;
      state.verifyingChain = false;
      if (!quietReverify && btn) { btn.disabled = false; btn.textContent = 'RE-VERIFY'; }
      syncHeroChainBadge();
      const trayPop = $('tray-popover');
      if (trayPop && !trayPop.classList.contains('hidden')) renderTrayPopover();
      syncSystemBadge();
      if (state.view === 'ops') renderOps({ live: true });
    }
  }

  async function runDaemonControl(action) {
    if (state.daemonBusy) return;
    if (action === 'stop') state.userStoppedDaemon = true;
    else if (action === 'start' || action === 'restart') state.userStoppedDaemon = false;
    state.daemonBusy = true;
    renderTrayPopover();
    if (state.view === 'ops') renderOps();
    try {
      const res = await invoke('daemon_control', { action });
      if (state.ops) {
        state.ops.daemon_socket_present = res.running;
        state.ops.daemon_pid = res.pid;
      }
      syncFooterDaemon(res.running, res.pid);
      showToast(res.detail || `Daemon ${action} complete`, !res.ok);
      if (res.running) await refreshAll({ background: Boolean(state.overview) });
      if (state.view === 'ops') renderOps();
    } catch (err) {
      reportFault(`DAEMON ${action.toUpperCase()} FAILED`)(err);
    } finally {
      state.daemonBusy = false;
      renderTrayPopover();
      if (state.view === 'ops') renderOps();
    }
  }

  async function runSleepNow(agent = null, dryRun = false) {
    if (state.sleepBusy) return;
    state.sleepBusy = true;
    const bDry = $('btn-sleep-dry');
    const bNow = $('btn-sleep-now');
    if (bDry) bDry.disabled = true;
    if (bNow) { bNow.disabled = true; bNow.textContent = dryRun ? 'PREVIEWING…' : 'DREAMING…'; }
    try {
      const res = await invoke('run_sleep_now', { agent, dryRun });
      const raw = res.detail || res.summary;
      openReportModal({
        title: dryRun ? 'SLEEP CONSOLIDATION · DRY RUN' : 'SLEEP CONSOLIDATION REPORT',
        badge: res.ok ? 'COMPLETE ✓' : 'ERROR',
        tone: res.ok ? 'ok' : 'fault',
        rawText: raw,
        contentNode: renderSleepPretty(raw),
      });
      showToast(res.summary);
      if (!dryRun) await refreshAll();
    } catch (err) {
      openReportModal({
        title: 'SLEEP CONSOLIDATION ERROR',
        badge: 'FAILED',
        tone: 'fault',
        rawText: errText(err),
      });
      reportFault('SLEEP RUN FAILED')(err);
    } finally {
      state.sleepBusy = false;
      if (bDry) bDry.disabled = false;
      if (bNow) { bNow.disabled = false; bNow.textContent = 'RUN SLEEP NOW'; }
    }
  }

  function setBtnLabel(btn, text) {
    if (!btn) return;
    const lbl = btn.querySelector('.btn-lbl');
    if (lbl) lbl.textContent = text;
    else btn.textContent = text;
  }

  async function runDoctor() {
    const btn = $('btn-ops-doctor');
    if (btn) { btn.disabled = true; setBtnLabel(btn, 'CHECKING…'); }
    try {
      const res = await invoke('run_doctor');
      const raw = res.detail || res.summary;
      openReportModal({
        title: 'KIROKU SYSTEM DIAGNOSTIC',
        badge: res.ok ? 'HEALTHY ✓' : 'ISSUES FOUND',
        tone: res.ok ? 'ok' : 'fault',
        rawText: raw,
        contentNode: renderDoctorPretty(raw),
      });
    } catch (err) {
      reportFault('DOCTOR FAILED')(err);
    } finally {
      if (btn) { btn.disabled = false; setBtnLabel(btn, 'RUN DOCTOR'); }
    }
  }

  function syncFooterDaemon(online, pid) {
    $('footer-daemon').textContent = online ? 'ONLINE' : 'OFFLINE';
    $('footer-dot').classList.toggle('offline', !online);
    $('footer-pid').textContent = online && pid ? `PID ${pid}` : 'STANDALONE';
  }

  async function runBackupNow() {
    if (state.backingUp) return;
    state.backingUp = true;
    const opsBtn = $('btn-ops-backup');
    const trayBtn = $('tray-act-backup');
    if (opsBtn) { opsBtn.disabled = true; setBtnLabel(opsBtn, 'BACKING UP…'); }
    if (trayBtn) { trayBtn.disabled = true; setBtnLabel(trayBtn, 'BACKING UP…'); }
    try {
      const res = await invoke('run_backup_now');
      const warns = (res && Array.isArray(res.warnings)) ? res.warnings.filter(Boolean) : [];
      const pushPending = Boolean(res && (res.push_pending || res.raw?.offsite_vault?.push_pending === true))
        || warns.some((w) => /push_pending|push pending|vault push/i.test(String(w)));
      if (!res) {
        showToast('Backup failed: empty response', true);
      } else if (res.skipped) {
        const why = res.reason || res.summary || 'no destinations written';
        showToast(res.reason ? `Backup skipped: ${res.reason}` : why, true);
      } else if (res.ok === false || res.error) {
        const errMsg = res.error || res.reason || res.summary || 'Backup failed';
        showToast(`Backup failed: ${errMsg}`, true);
      } else if (warns.length) {
        const head = pushPending
          ? 'Backup saved (vault push pending)'
          : `Backup saved with ${warns.length} warning${warns.length === 1 ? '' : 's'}`;
        showToast(`${head}: ${warns[0]}`, true);
      } else if (pushPending) {
        showToast('Backup saved · offsite Git vault push pending', true);
      } else {
        showToast(res.summary || 'Backup complete');
      }
      invoke('get_ops_snapshot').then((ops) => {
        if (ops) {
          state.ops = ops;
          if (state.view === 'ops') renderOps({ live: true });
          const trayPop = $('tray-popover');
          if (trayPop && !trayPop.classList.contains('hidden')) renderTrayPopover();
        }
      }).catch(() => {});
    } catch (err) {
      reportFault('BACKUP FAILED')(err);
    } finally {
      state.backingUp = false;
      if (opsBtn) { opsBtn.disabled = false; setBtnLabel(opsBtn, 'RUN BACKUP'); }
      if (trayBtn) { trayBtn.disabled = false; setBtnLabel(trayBtn, 'BACKUP NOW'); }
    }
  }

  async function runSyncMarkdownNow(btn = null) {
    if (state.syncingMarkdown) return;
    state.syncingMarkdown = true;
    const targetBtn = btn || $('btn-sync-markdown');
    if (targetBtn) { targetBtn.disabled = true; targetBtn.textContent = 'SYNCING…'; }
    try {
      const res = await invoke('run_sync_markdown');
      showToast(res.summary || 'Markdown mirror synced', !res.ok);
    } catch (err) {
      reportFault('Markdown sync failed')(err);
    } finally {
      state.syncingMarkdown = false;
      const doneBtn = btn || $('btn-sync-markdown');
      if (doneBtn) { doneBtn.disabled = false; doneBtn.textContent = 'SYNC MARKDOWN NOW'; }
    }
  }

  const isFreshPreviewMode = () => Boolean(bootSplash.inSplashOnboarding && bootSplash.previewMode);

  function createFreshPreviewFixtures() {
    const status = {
      db_exists: false,
      needs_onboarding: true,
      episodes: 0,
      raw_turns: 0,
      kiroku_bin: '/Applications/Kiroku Chronicle.app/Contents/MacOS/kiroku',
      data_dir: '~/.local/share/kiroku',
      os_username: 'user',
      existing_prompts: [],
      bootstrap_md: (state.setup.status && state.setup.status.bootstrap_md)
        || '# Kiroku BOOTSTRAP.md (Preview)\n\n1. Run `kiroku init --recommend`\n2. Run `kiroku install-mcp --apply`\n3. Run `kiroku backfill-prepare --discover`\n',
    };
    const harnesses = [
      {
        slug: 'claude',
        name: 'Claude Code',
        kind: 'harness',
        detected: true,
        mcp_wired: false,
        config_path: '~/.claude.json',
        default_brief_budget: 8192,
        wired_brief_budget: null,
        wired_agent_id: null,
        available_lineages: ['opus', 'sonnet'],
      },
      {
        slug: 'antigravity',
        name: 'Antigravity',
        kind: 'harness',
        detected: true,
        mcp_wired: false,
        config_path: '~/.gemini/antigravity/mcp_config.json',
        default_brief_budget: 16384,
        wired_brief_budget: null,
        wired_agent_id: null,
        available_lineages: ['neon', 'helium'],
      },
      {
        slug: 'opencode',
        name: 'OpenCode',
        kind: 'harness',
        detected: true,
        mcp_wired: false,
        config_path: '~/.config/opencode/opencode.json',
        default_brief_budget: 8192,
        wired_brief_budget: null,
        wired_agent_id: null,
        available_lineages: ['opus', 'codex'],
      },
      {
        slug: 'codex',
        name: 'Codex CLI',
        kind: 'harness',
        detected: true,
        mcp_wired: false,
        config_path: '~/.codex/config.toml',
        default_brief_budget: 8192,
        wired_brief_budget: null,
        wired_agent_id: null,
        available_lineages: ['codex'],
      },
    ];
    const initDraft = {
      lineage_mode: 'multi-lineage',
      agent_id: 'default',
      embed_model: 'balanced',
      user_aliases: ['user'],
      timezone: 'UTC',
      watcher_enabled: true,
      watcher_interval_secs: 120,
      force_config: false,
    };
    const discover = {
      total_turns: 428,
      harnesses: [
        ['claude_code', 214],
        ['antigravity', 132],
        ['codex', 82],
      ],
      by_agent: [
        ['opus', 214],
        ['neon', 132],
        ['default', 82],
      ],
      models_discovered: [
        {
          model_name: 'claude-opus-4-6',
          turns: 214,
          sessions: 14,
          resolved_lineage: 'opus',
          is_fallback: false,
          harnesses: ['claude_code'],
        },
        {
          model_name: 'gemini-3-pro',
          turns: 132,
          sessions: 9,
          resolved_lineage: 'neon',
          is_fallback: false,
          harnesses: ['antigravity'],
        },
        {
          model_name: 'gpt-5.3-codex-preview',
          turns: 82,
          sessions: 5,
          resolved_lineage: 'default',
          is_fallback: true,
          harnesses: ['codex'],
        },
      ],
    };
    return { status, harnesses, initDraft, discover };
  }

  function recomputePreviewByAgent(disc) {
    if (!disc || !Array.isArray(disc.models_discovered)) return;
    const map = new Map();
    disc.models_discovered.forEach((m) => {
      const ag = m.resolved_lineage || 'default';
      map.set(ag, (map.get(ag) || 0) + (m.turns || 0));
    });
    disc.by_agent = [...map.entries()].sort((a, b) => b[1] - a[1]);
  }

  function restoreRealSetupState() {
    const saved = state.setup._savedReal;
    if (!saved) return;
    state.setup.status = saved.status;
    state.setup.initDraft = saved.initDraft;
    state.setup.discover = saved.discover;
    state.setup.backfillResult = saved.backfillResult;
    state.setup.finishHarnessAgents = saved.finishHarnessAgents;
    state.setup.editHarnessSlug = saved.editHarnessSlug;
    state.setup.customHarnessOpen = saved.customHarnessOpen;
    state.setup.remapModel = saved.remapModel;
    state.setup.expandedPrompt = saved.expandedPrompt;
    state.setup.handoffProbe = saved.handoffProbe;
    delete state.setup.previewHarnesses;
    delete state.setup._savedReal;
  }

  function wizardHarnesses() {
    return isFreshPreviewMode()
      ? (state.setup.previewHarnesses || [])
      : ((state.ops && state.ops.harnesses) || (state.setup.status && state.setup.status.harnesses) || []);
  }

  function wizardLineageOptions(current) {
    if (!isFreshPreviewMode()) return defaultLineageOptions(current);
    const discAgents = ((state.setup.discover && state.setup.discover.by_agent) || []).map(([ag]) => ag);
    const ids = uniqueValues([current, 'default', 'opus', 'neon', 'sonnet', 'codex', ...discAgents])
      .map((id) => String(id || '').trim())
      .filter((id) => id && !NON_AGENTS.has(id.toLowerCase()));
    return ids.map((id) => ({
      value: id,
      label: id.toUpperCase(),
      sub: id === 'default' ? 'FALLBACK' : 'PREVIEW',
      agentId: id,
    }));
  }

  async function applySelectedHarnessMcp(harnessOverride) {
    if (isFreshPreviewMode()) {
      const hs = state.setup.previewHarnesses || [];
      if (harnessOverride === 'all') {
        hs.forEach((item) => { item.mcp_wired = true; });
        showToast('Preview mode: wired MCP into all detected harnesses');
      } else {
        const target = hs.find((item) => item.slug === harnessOverride);
        if (target) target.mcp_wired = true;
        showToast(`Preview mode: wired MCP into ${target ? target.name : harnessOverride}`);
      }
      if (setupOpen()) renderSetupWizard();
      return;
    }
    const h = harnessOverride || (selectedHarness() && selectedHarness().slug);
    if (!h) return;
    const agentId = state.wizardAgent || (state.configOriginal && state.configOriginal.default_agent_id) || 'default';
    const budget = state.wizardBudget || 8192;
    const btn = $('btn-apply-mcp');
    if (btn) { btn.disabled = true; btn.textContent = 'APPLYING…'; }
    try {
      const res = await invoke('apply_harness_mcp', { harness: h, agentId, budget });
      const [ops, st] = await Promise.all([
        invoke('get_ops_snapshot').catch(() => null),
        invoke('get_setup_status').catch(() => null),
      ]);
      if (ops) state.ops = ops;
      if (st) {
        state.setup.status = st;
        if (!ops && state.ops && Array.isArray(st.harnesses)) {
          state.ops.harnesses = st.harnesses;
        }
      }
      if (state.view === 'ops') renderOps();
      if (setupOpen()) renderSetupWizard();
      showToast(res.summary);
    } catch (err) {
      reportFault('MCP APPLY FAILED')(err);
    } finally {
      if (btn) { btn.disabled = false; updateWizardPreview(); }
    }
  }

  async function runSyncHarnesses(initMarkers = true) {
    if (isFreshPreviewMode()) {
      showToast('Preview mode: synced skills & plugins');
      return;
    }
    const btn = $('btn-sync-harnesses');
    if (btn) { btn.disabled = true; btn.textContent = 'SYNCING…'; }
    try {
      const res = await invoke('run_sync_harnesses', { initMarkers });
      showToast(res.summary);
    } catch (err) {
      reportFault('HARNESS SYNC FAILED')(err);
    } finally {
      if (btn) { btn.disabled = false; btn.textContent = 'SYNC SKILLS'; }
    }
  }

  // ---- FIRST-TIME SETUP & HISTORICAL BACKPROPAGATION WIZARD ----
  const setupOpen = () => !$('setup-backdrop').classList.contains('hidden');

  function stopSplashAgentWatcher() {
    if (bootSplash.agentWatchTimer) {
      clearInterval(bootSplash.agentWatchTimer);
      bootSplash.agentWatchTimer = null;
    }
  }

  function closeSetupWizard() {
    if (state.setup.busy) return;
    closeActiveDropdown();
    stopSplashAgentWatcher();
    restoreRealSetupState();
    const bd = $('setup-backdrop');
    bd.classList.add('hidden');
    bd.classList.remove('in-splash');
    if (bootSplash.inSplashOnboarding) {
      bootSplash.inSplashOnboarding = false;
      const splashEl = $('boot-splash');
      if (splashEl) splashEl.classList.remove('onboarding-active');
      if (bootSplash.previewMode) {
        const dock = $('boot-preview-dock');
        if (dock) dock.classList.remove('hidden');
      } else if (typeof state._resumeBootAfterOnboarding === 'function') {
        state._resumeBootAfterOnboarding();
      }
    }
  }

  function buildAutonomousBootstrapPrompt(st) {
    const detected = wizardHarnesses()
      .filter((h) => h.detected)
      .map((h) => `${h.name} (${h.mcp_wired ? (h.slug === 'hermes' ? 'plugin wired' : 'wired') : 'not wired'})`);
    const existing = st && st.db_exists;
    return [
      existing
        ? 'Please review and complete my Kiroku setup and historical backpropagation using Kiroku\'s canonical BOOTSTRAP.md runbook.'
        : 'Please set up Kiroku (記録) for me end-to-end by following Kiroku\'s canonical BOOTSTRAP.md runbook.',
      '',
      '## Local Environment Context',
      `- Data directory: \`${(st && st.data_dir) || '~/.local/share/kiroku'}\``,
      `- Store status: ${existing ? `existing chronicle (${fmtNum(st.episodes)} episodes, ${fmtNum(st.raw_turns)} raw turns)` : 'fresh installation (not yet initialized)'}`,
      `- Kiroku server binary: \`${(st && st.kiroku_bin) || 'not yet installed — install prebuilt release or build from rust/'}\``,
      detected.length ? `- Detected harnesses & orchestrators: ${detected.join(', ')}` : '- Harnesses & orchestrators: probe my machine for Claude Code, Antigravity, Codex, Cursor, OpenCode, Grok, Hermes Agent, Pi/OMP, and orchestrators (T3 Code, Herdr).',
      '',
      '## Steps',
      '1. Confirm my preferences first (Multi-Lineage vs Single-Agent mode, which harnesses/profiles to connect, and whether I want English-primary or Multilingual/CJK embeddings).',
      '2. Run `kiroku init --recommend` (read-only hardware probe) and initialize/configure with the recommended ONNX tier.',
      '3. Wire MCP into my chosen harnesses (`kiroku install-mcp --apply`), use `kiroku install-hermes-plugin --apply` for Hermes Agent, and run `kiroku sync-harnesses --apply` (inspect any pre-existing `CLAUDE.md` / `GEMINI.md` / `AGENTS.md` files first and confirm before passing `--init-markers` to append fenced protocol blocks).',
      '4. Run `kiroku backfill-prepare --discover`, show me any unmapped/fallback models to alias via `kiroku alias set`, then run `kiroku backfill-prepare` so each lineage can self-author its own autobiographical history.',
      '5. Verify everything with `kiroku doctor` and `kiroku verify`.',
    ].join('\n');
  }

  function embedPresetFromConfig(cfg, cat) {
    if (!cfg || !cfg.exists) return null;
    const backend = String(cfg.embedder_backend || 'onnx').trim().toLowerCase();
    if (backend === 'none') return 'none';
    if (backend === 'http') return 'http';
    const modelLc = String(cfg.embedder_model || '').trim().toLowerCase();
    if (!modelLc) return (cat && cat.recommended_en) || 'balanced';
    if (cat && Array.isArray(cat.models)) {
      const hit = cat.models.find((m) => (
        String(m.model_id || '').toLowerCase() === modelLc
        || String(m.preset || '').toLowerCase() === modelLc
      ));
      if (hit && hit.preset) return hit.preset;
    }
    if (modelLc === 'fast' || modelLc.includes('bge-small-en-v1.5')) return 'fast';
    if (modelLc === 'multilingual' || modelLc.includes('arctic-embed-m-v2')) return 'multilingual';
    if (modelLc === 'heavy' || modelLc.includes('bge-m3')) return 'heavy';
    if (modelLc === 'balanced' || modelLc.includes('bge-base-en-v1.5')) return 'balanced';
    return 'keep';
  }

  function sanitizeAgentSlug(raw) {
    return String(raw || '')
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, '-')
      .replace(/^[-_]+|[-_]+$/g, '');
  }

  function buildSetupDownloadMeterNode(presetHint) {
    const cat = state.embedderCatalog;
    const prog = state.embedderDownloadProgress;
    const preset = (prog && prog.preset) || presetHint || 'balanced';
    const spec = (cat && Array.isArray(cat.models))
      ? cat.models.find((m) => m.preset === preset)
      : null;
    const approxMb = spec ? Number(spec.approx_disk_mb || 0) : 0;
    const pct = prog ? Math.max(0, Math.min(100, Number(prog.percent || 0))) : 0;
    const dlMb = prog ? (Number(prog.downloaded_bytes || 0) / (1024 * 1024)) : 0;
    const totMb = prog && prog.total_bytes
      ? (Number(prog.total_bytes) / (1024 * 1024))
      : approxMb;
    const bps = prog ? Number(prog.speed_bps || 0) : 0;
    const speedTxt = bps >= 1024 * 1024
      ? `${(bps / (1024 * 1024)).toFixed(1)} MB/s`
      : bps >= 1024
        ? `${Math.round(bps / 1024)} KB/s`
        : '';
    const etaTxt = prog && prog.eta_secs !== null && prog.eta_secs !== undefined
      ? `ETA ${fmtDurShort(prog.eta_secs)}`
      : '';
    const leftTxt = prog && prog.phase === 'verifying'
      ? 'VERIFYING SHA-256…'
      : totMb > 0
        ? `${pct.toFixed(0)}% · ${Math.round(dlMb)} / ${Math.round(totMb)} MB`
        : `${pct.toFixed(0)}%`;
    const rightTxt = prog && prog.phase === 'verifying'
      ? ''
      : [speedTxt, etaTxt].filter(Boolean).join(' · ') || 'CONNECTING…';
    const box = el('div', 'embed-dl-progress');
    box.dataset.dlPreset = prog && prog.preset ? prog.preset : '*';
    box.dataset.dlDiskMb = String(approxMb);
    const top = el('div', 'embed-dl-top');
    top.append(el('span', 'embed-dl-pct', leftTxt), el('span', 'embed-dl-meta', rightTxt));
    const track = el('div', 'embed-dl-track');
    const fill = el('div', 'embed-dl-fill');
    fill.style.width = `${Math.max(4, pct).toFixed(1)}%`;
    track.appendChild(fill);
    box.append(top, track);
    return box;
  }
  // Precomputed 4D Tesseract (16 vertices, 32 edges) for the Human Setup tactical calibration deck
  const SETUP_TESSERACT = (() => {
    const verts = [];
    for (let i = 0; i < 16; i++) {
      verts.push([
        i & 1 ? 1 : -1,
        i & 2 ? 1 : -1,
        i & 4 ? 1 : -1,
        i & 8 ? 1 : -1,
      ]);
    }
    const edges = [];
    for (let i = 0; i < 16; i++) {
      for (let bit = 0; bit < 4; bit++) {
        const j = i ^ (1 << bit);
        if (j > i) edges.push([i, j, bit === 3]);
      }
    }
    return { verts, edges };
  })();

  function drawSetupChoiceCanvases() {
    const isLight = state.theme === 'light';
    const t = reduceMotion.matches ? 0.9 : state.time;

    const rot3 = (vx, vy, vz, ax, ay, az) => {
      const cy = Math.cos(ay), sy = Math.sin(ay);
      const x1 = vx * cy - vz * sy;
      const z1 = vx * sy + vz * cy;
      const cx1 = Math.cos(ax), sx1 = Math.sin(ax);
      const y2 = vy * cx1 - z1 * sx1;
      const z2 = vy * sx1 + z1 * cx1;
      const cz = Math.cos(az), sz = Math.sin(az);
      return [x1 * cz - y2 * sz, x1 * sz + y2 * cz, z2];
    };

    // LEFT 3D CANVAS — AUTONOMOUS SETUP:
    // Startup-grade cyber-mil holographic core (RESEED halftone wave + 3 true-3D gyroscopic reticle rings
    // with degree ticks & racing telemetry packets + dual-pass bloom geodesic icosahedron + inner octahedron)
    const cAuto = $('setup-canvas-auto');
    if (cAuto) {
      const rect = cAuto.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const pw = Math.round(rect.width * dpr), ph = Math.round(rect.height * dpr);
        if (cAuto.width !== pw || cAuto.height !== ph) { cAuto.width = pw; cAuto.height = ph; }
        const ctx = cAuto.getContext('2d');
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        const w = rect.width, h = rect.height;
        ctx.clearRect(0, 0, w, h);

        const cx = w * 0.5, cy = h * 0.50;
        const R = Math.min(w, h) * 0.34;
        const scanX = ((t * 0.34) % 1.45) - 0.22;

        // Layer 1: RESEED halftone dot-matrix wave ribbon
        const dotCols = Math.ceil(w / 14);
        const dotRows = Math.ceil(h / 11);
        const dimD = [], hiD = [];
        for (let x = 0; x < dotCols; x++) {
          const nx = x / Math.max(1, dotCols);
          const sb = Math.exp(-Math.pow((nx - scanX) / 0.09, 2));
          for (let y = 0; y < dotRows; y++) {
            const ny = y / Math.max(1, dotRows);
            const wv = Math.sin(nx * 6.5 + ny * 2.1 + t * 0.85) * 0.52 + Math.cos(nx * 12.0 - t * 0.5) * 0.48;
            const env = Math.exp(-Math.pow((ny - (0.50 + wv * 0.18)) / 0.24, 2));
            if (env < 0.26) continue;
            const px = x * 14 + 4, py = y * 11 + 4;
            if (sb > 0.36 || env > 0.82) hiD.push(px, py); else dimD.push(px, py);
          }
        }
        ctx.fillStyle = isLight ? 'rgba(17,21,29,0.11)' : 'rgba(190,215,248,0.12)';
        for (let i = 0; i < dimD.length; i += 2) ctx.fillRect(dimD[i], dimD[i + 1], 1.4, 1.4);
        ctx.fillStyle = isLight ? 'rgba(0,100,130,0.42)' : 'rgba(24,236,255,0.44)';
        for (let i = 0; i < hiD.length; i += 2) ctx.fillRect(hiD[i], hiD[i + 1], 2.0, 2.0);

        const fov = 480, camD = 420;
        const proj = (x, y, z) => {
          const s = fov / Math.max(90, camD + z);
          return { sx: cx + x * s, sy: cy + y * s, z, s };
        };

        // Tactical axis hairlines + micro corner brackets
        ctx.save();
        ctx.strokeStyle = isLight ? 'rgba(0,100,130,0.16)' : 'rgba(24,236,255,0.16)';
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(16, cy); ctx.lineTo(cx - R * 1.42, cy);
        ctx.moveTo(cx + R * 1.42, cy); ctx.lineTo(w - 16, cy);
        ctx.moveTo(cx, 12); ctx.lineTo(cx, cy - R * 1.18);
        ctx.moveTo(cx, cy + R * 1.18); ctx.lineTo(cx, h - 12);
        ctx.stroke();

        // 3 True-3D Gyroscopic Reticle Rings
        const drawRing = (rad, ax, ay, az, color, lw, dash, ticks) => {
          ctx.save();
          ctx.beginPath();
          if (dash) ctx.setLineDash(dash);
          for (let i = 0; i <= 64; i++) {
            const a = (i / 64) * Math.PI * 2;
            const [rx, ry, rz] = rot3(Math.cos(a) * rad, 0, Math.sin(a) * rad, ax, ay, az);
            const p = proj(rx, ry, rz);
            if (i === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
          }
          ctx.strokeStyle = color; ctx.lineWidth = lw; ctx.stroke();
          ctx.setLineDash([]);
          if (ticks) {
            ctx.beginPath();
            for (let i = 0; i < 24; i++) {
              const a = (i / 24) * Math.PI * 2;
              const ext = i % 6 === 0 ? 1.09 : 1.04;
              const [x1, y1, z1] = rot3(Math.cos(a) * rad, 0, Math.sin(a) * rad, ax, ay, az);
              const [x2, y2, z2] = rot3(Math.cos(a) * rad * ext, 0, Math.sin(a) * rad * ext, ax, ay, az);
              const p1 = proj(x1, y1, z1), p2 = proj(x2, y2, z2);
              ctx.moveTo(p1.sx, p1.sy); ctx.lineTo(p2.sx, p2.sy);
            }
            ctx.strokeStyle = color; ctx.lineWidth = 1; ctx.stroke();
          }
          ctx.restore();
        };

        drawRing(R * 1.30, 0.34 + Math.sin(t * 0.42) * 0.08, t * 0.42, 0.14,
          isLight ? 'rgba(0,100,130,0.40)' : 'rgba(24,236,255,0.44)', 1.2, null, true);
        drawRing(R * 1.12, 1.05 + Math.cos(t * 0.36) * 0.12, -t * 0.56, -0.40,
          isLight ? 'rgba(154,27,181,0.40)' : 'rgba(234,94,255,0.46)', 1.1, [4, 5], false);
        drawRing(R * 1.48, -0.52, t * 0.24 + 0.8, 0.48,
          isLight ? 'rgba(143,78,0,0.28)' : 'rgba(255,190,59,0.28)', 0.9, [3, 8], false);

        // Racing luminous telemetry packets on the inclined ring
        for (let i = 0; i < 4; i++) {
          const a = t * 1.65 + i * Math.PI * 0.5;
          const [rx, ry, rz] = rot3(Math.cos(a) * R * 1.12, 0, Math.sin(a) * R * 1.12,
            1.05 + Math.cos(t * 0.36) * 0.12, -t * 0.56, -0.40);
          const p = proj(rx, ry, rz);
          ctx.fillStyle = isLight ? '#006482' : '#ffffff';
          ctx.fillRect(p.sx - 2, p.sy - 2, 4, 4);
        }

        // Outer Geodesic Icosahedron with depth-split front/back dual-pass bloom
        const icoP = BOOT_ICO.verts.map(([vx, vy, vz]) => {
          const [rx, ry, rz] = rot3(vx * R * 0.82, vy * R * 0.82, vz * R * 0.82, t * 0.42 + 0.35, t * 0.66, t * 0.18);
          return proj(rx, ry, rz);
        });
        const backP = new Path2D(), frontP = new Path2D();
        BOOT_ICO.edges.forEach(([i, j]) => {
          const a = icoP[i], b = icoP[j];
          const tgt = (a.z + b.z) * 0.5 < 0 ? frontP : backP;
          tgt.moveTo(a.sx, a.sy); tgt.lineTo(b.sx, b.sy);
        });
        ctx.strokeStyle = isLight ? 'rgba(0,100,130,0.20)' : 'rgba(24,236,255,0.18)';
        ctx.lineWidth = 0.85; ctx.stroke(backP);
        if (!isLight) {
          ctx.strokeStyle = 'rgba(24,236,255,0.22)'; ctx.lineWidth = 4.2; ctx.stroke(frontP);
        }
        ctx.strokeStyle = isLight ? 'rgba(0,100,130,0.78)' : 'rgba(24,236,255,0.88)';
        ctx.lineWidth = 1.35; ctx.stroke(frontP);

        // Hard-edged vertex diamonds + crosshairs on closest peaks
        icoP.forEach((p, idx) => {
          const front = p.z < 0;
          const sz = front ? 3.8 : 2.0;
          const isMag = idx % 4 === 0;
          ctx.fillStyle = isLight
            ? (isMag ? (front ? '#9a1bb5' : 'rgba(154,27,181,0.35)') : (front ? '#006482' : 'rgba(0,100,130,0.35)'))
            : (isMag ? (front ? '#ea5eff' : 'rgba(234,94,255,0.35)') : (front ? '#9ef7ff' : 'rgba(24,236,255,0.32)'));
          ctx.fillRect(p.sx - sz * 0.5, p.sy - sz * 0.5, sz, sz);
          if (front && isMag) {
            ctx.fillRect(p.sx - 6, p.sy - 0.5, 12, 1);
            ctx.fillRect(p.sx - 0.5, p.sy - 6, 1, 12);
          }
        });

        // Counter-rotating Magenta Inner Octahedron
        const octP = BOOT_ICO.octVerts.map(([vx, vy, vz]) => {
          const [rx, ry, rz] = rot3(vx * R * 0.42, vy * R * 0.42, vz * R * 0.42, -t * 0.72, -t * 0.94, t * 0.34);
          return proj(rx, ry, rz);
        });
        ctx.beginPath();
        BOOT_ICO.octEdges.forEach(([i, j]) => { ctx.moveTo(octP[i].sx, octP[i].sy); ctx.lineTo(octP[j].sx, octP[j].sy); });
        if (!isLight) { ctx.strokeStyle = 'rgba(234,94,255,0.22)'; ctx.lineWidth = 3.8; ctx.stroke(); }
        ctx.strokeStyle = isLight ? 'rgba(154,27,181,0.68)' : 'rgba(234,94,255,0.82)';
        ctx.lineWidth = 1.2; ctx.stroke();

        // Orbiting 3D constellation squares
        BOOT_ICO.dust.slice(0, 24).forEach((d) => {
          const ang = d.a + t * d.spd * 1.4;
          const p = proj(Math.cos(ang) * R * d.r * 0.95, d.y * R * 0.78, Math.sin(ang) * R * d.r * 0.95);
          const sz = p.z < 0 ? 2.4 : 1.5;
          ctx.fillStyle = isLight
            ? (d.accent ? 'rgba(154,27,181,0.45)' : 'rgba(0,100,130,0.34)')
            : (d.accent ? 'rgba(234,94,255,0.64)' : 'rgba(24,236,255,0.48)');
          ctx.fillRect(p.sx - sz * 0.5, p.sy - sz * 0.5, sz, sz);
        });
        ctx.restore();
      }
    }

    // RIGHT 3D CANVAS — HUMAN SETUP:
    // Forward-gliding 3D topographic wireframe terrain with emerald radar bloom wavefront +
    // rotating 4D Tesseract (Hypercube) projected 4D -> 3D -> 2D + orbital calibration ring!
    const cHuman = $('setup-canvas-human');
    if (cHuman) {
      const rect = cHuman.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const pw = Math.round(rect.width * dpr), ph = Math.round(rect.height * dpr);
        if (cHuman.width !== pw || cHuman.height !== ph) { cHuman.width = pw; cHuman.height = ph; }
        const ctx = cHuman.getContext('2d');
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        const w = rect.width, h = rect.height;
        ctx.clearRect(0, 0, w, h);

        const cx = w * 0.5, horizonY = h * 0.56;
        const waveZ = (t * 0.68) % 1.0;

        // Layer 1: Forward-gliding 3D topographic wireframe terrain (emerald + amber peaks)
        const cols = 24, rows = 13;
        const spanX = w * 2.1, stepX = spanX / (cols - 1);
        const depthStep = 32;
        const scrollZ = (t * 58) % depthStep;
        const fovT = w * 0.62;
        const camY = 92;
        const tiltX = 0.24;
        const cosX = Math.cos(tiltX), sinX = Math.sin(tiltX);

        const gridPts = [];
        for (let r = 0; r < rows; r++) {
          const rowNorm = r / (rows - 1);
          const vz = (rows - 1 - r) * depthStep + 85 - scrollZ;
          const phaseZ = vz + Math.floor((t * 58) / depthStep) * depthStep;
          const pulse = Math.exp(-Math.pow((rowNorm - waveZ) / 0.11, 2));
          const row = [];
          for (let c = 0; c < cols; c++) {
            const vx = (c - (cols - 1) * 0.5) * stepX;
            const centerDip = 1 - Math.exp(-Math.pow(vx / (spanX * 0.22), 2)) * 0.65;
            const ridge = (
              Math.sin(vx * 0.018 + t * 0.9) * 16
              + Math.cos(phaseZ * 0.025 - t * 0.6) * 14
            ) * centerDip;
            const vy = camY - ridge;
            const ry = vy * cosX - vz * sinX;
            const rz = Math.max(55, vy * sinX + vz * cosX);
            const sc = fovT / rz;
            row.push({
              sx: cx + vx * sc,
              sy: horizonY + ry * sc,
              elev: Math.max(0, Math.min(1, (ridge + 26) / 56)),
              pulse,
            });
          }
          gridPts.push(row);
        }

        ctx.save();
        for (let r = 0; r < rows; r++) {
          const alpha = 0.08 + Math.pow(r / rows, 1.25) * 0.36;
          ctx.lineWidth = r % 3 === 0 ? 1.15 : 0.75;
          ctx.beginPath();
          for (let c = 0; c < cols; c++) {
            const p = gridPts[r][c];
            if (c === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
          }
          ctx.strokeStyle = isLight
            ? `rgba(4,106,77,${(alpha * 0.85).toFixed(3)})`
            : `rgba(62,232,168,${alpha.toFixed(3)})`;
          ctx.stroke();

          if (gridPts[r][0].pulse > 0.34) {
            if (!isLight) {
              ctx.lineWidth = 4.0;
              ctx.strokeStyle = `rgba(62,232,168,${(gridPts[r][0].pulse * 0.22).toFixed(3)})`;
              ctx.stroke();
            }
            ctx.lineWidth = 1.5;
            ctx.strokeStyle = isLight ? 'rgba(4,106,77,0.75)' : 'rgba(170,255,220,0.88)';
            ctx.stroke();
          }
        }
        ctx.lineWidth = 0.7;
        ctx.strokeStyle = isLight ? 'rgba(17,21,29,0.08)' : 'rgba(160,230,205,0.11)';
        ctx.beginPath();
        for (let c = 0; c < cols; c += 2) {
          for (let r = 0; r < rows; r++) {
            const p = gridPts[r][c];
            if (r === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
          }
        }
        ctx.stroke();

        // Summit amber glints when radar wavefront sweeps over ridges
        for (let r = 2; r < rows; r++) {
          for (let c = 0; c < cols; c++) {
            const p = gridPts[r][c];
            if (p.elev < 0.62 && p.pulse < 0.55) continue;
            const sz = p.pulse > 0.55 ? 3.0 : 2.0;
            ctx.fillStyle = isLight
              ? (p.elev > 0.78 ? 'rgba(143,78,0,0.75)' : 'rgba(4,106,77,0.65)')
              : (p.elev > 0.78 ? 'rgba(255,190,59,0.88)' : 'rgba(62,232,168,0.80)');
            ctx.fillRect(p.sx - sz * 0.5, p.sy - sz * 0.5, sz, sz);
          }
        }

        // Layer 2: Horizontal calibration reticle ring hovering under the 4D Tesseract
        const coreY = h * 0.44;
        const tScale = Math.min(w, h) * 0.25;
        const projH = (x, y, z) => {
          const s = 440 / Math.max(90, 410 + z);
          return { sx: cx + x * s, sy: coreY + y * s, z, s };
        };
        ctx.beginPath();
        ctx.setLineDash([4, 5]);
        for (let i = 0; i <= 60; i++) {
          const a = (i / 60) * Math.PI * 2;
          const [rx, ry, rz] = rot3(Math.cos(a) * tScale * 1.48, 0, Math.sin(a) * tScale * 1.48, 0.42, -t * 0.35, 0.08);
          const p = projH(rx, ry + tScale * 0.62, rz);
          if (i === 0) ctx.moveTo(p.sx, p.sy); else ctx.lineTo(p.sx, p.sy);
        }
        ctx.strokeStyle = isLight ? 'rgba(143,78,0,0.42)' : 'rgba(255,190,59,0.42)';
        ctx.lineWidth = 1.1; ctx.stroke();
        ctx.setLineDash([]);

        // Layer 3: True 4D Rotating Tesseract (XW + YW + XZ rotation -> 4D perspective -> 3D perspective!)
        const aXW = t * 0.64;
        const aYW = t * 0.41;
        const aXZ = -t * 0.38;
        const cXW = Math.cos(aXW), sXW = Math.sin(aXW);
        const cYW = Math.cos(aYW), sYW = Math.sin(aYW);
        const cXZ = Math.cos(aXZ), sXZ = Math.sin(aXZ);

        const tessP = SETUP_TESSERACT.verts.map(([x, y, z, w4]) => {
          // 4D XW rotation
          const x1 = x * cXW - w4 * sXW;
          const w1 = x * sXW + w4 * cXW;
          // 4D YW rotation
          const y2 = y * cYW - w1 * sYW;
          const w2 = y * sYW + w1 * cYW;
          // 3D XZ rotation
          const x3 = x1 * cXZ - z * sXZ;
          const z3 = x1 * sXZ + z * cXZ;
          // Perspective 4D -> 3D
          const p4 = 1.95 / (2.95 - w2);
          const [rx, ry, rz] = rot3(x3 * p4 * tScale, y2 * p4 * tScale, z3 * p4 * tScale, 0.38, 0.18, 0);
          return { ...projH(rx, ry, rz), w2 };
        });

        const backEdges = new Path2D();
        const frontEdges = new Path2D();
        const wStruts = new Path2D();
        SETUP_TESSERACT.edges.forEach(([i, j, isW]) => {
          const a = tessP[i], b = tessP[j];
          const tgt = isW ? wStruts : ((a.z + b.z) * 0.5 < 0 ? frontEdges : backEdges);
          tgt.moveTo(a.sx, a.sy); tgt.lineTo(b.sx, b.sy);
        });

        ctx.strokeStyle = isLight ? 'rgba(4,106,77,0.24)' : 'rgba(62,232,168,0.22)';
        ctx.lineWidth = 0.9; ctx.stroke(backEdges);

        // 4D W-dimension struts in glowing amber!
        if (!isLight) { ctx.strokeStyle = 'rgba(255,190,59,0.18)'; ctx.lineWidth = 3.6; ctx.stroke(wStruts); }
        ctx.strokeStyle = isLight ? 'rgba(143,78,0,0.68)' : 'rgba(255,190,59,0.76)';
        ctx.lineWidth = 1.15; ctx.stroke(wStruts);

        // Front 3D faces in glowing emerald!
        if (!isLight) { ctx.strokeStyle = 'rgba(62,232,168,0.22)'; ctx.lineWidth = 4.2; ctx.stroke(frontEdges); }
        ctx.strokeStyle = isLight ? 'rgba(4,106,77,0.85)' : 'rgba(62,232,168,0.92)';
        ctx.lineWidth = 1.45; ctx.stroke(frontEdges);

        // Hard-edged vertex nodes + crosshairs on near W-vertices
        tessP.forEach((p) => {
          const near = p.w2 > 0;
          const sz = near ? 3.8 : 2.2;
          ctx.fillStyle = isLight
            ? (near ? '#8f4e00' : 'rgba(4,106,77,0.60)')
            : (near ? '#ffbe3b' : 'rgba(170,255,220,0.70)');
          ctx.fillRect(p.sx - sz * 0.5, p.sy - sz * 0.5, sz, sz);
          if (near && p.z < 0) {
            ctx.fillRect(p.sx - 5.5, p.sy - 0.5, 11, 1);
            ctx.fillRect(p.sx - 0.5, p.sy - 5.5, 1, 11);
          }
        });
        ctx.restore();
      }
    }
  }

  async function openSetupWizard(step) {
    closeActiveDropdown();
    closeCmdk();
    closeSpotlight(false);
    $('tray-popover').classList.add('hidden');
    $('setup-backdrop').classList.remove('hidden');
    state.setup.step = step || 'choose';

    if (isFreshPreviewMode()) {
      if (!state.setup._savedReal) {
        state.setup._savedReal = {
          status: state.setup.status,
          initDraft: state.setup.initDraft,
          discover: state.setup.discover,
          backfillResult: state.setup.backfillResult,
          finishHarnessAgents: state.setup.finishHarnessAgents,
          editHarnessSlug: state.setup.editHarnessSlug,
          customHarnessOpen: state.setup.customHarnessOpen,
          remapModel: state.setup.remapModel,
          expandedPrompt: state.setup.expandedPrompt,
          handoffProbe: state.setup.handoffProbe,
        };
      }
      const fx = createFreshPreviewFixtures();
      state.setup.status = fx.status;
      state.setup.previewHarnesses = fx.harnesses;
      state.setup.initDraft = fx.initDraft;
      state.setup.discover = fx.discover;
      state.setup.backfillResult = null;
      state.setup.finishHarnessAgents = {};
      state.setup.editHarnessSlug = null;
      state.setup.customHarnessOpen = false;
      state.setup.remapModel = null;
      state.setup.expandedPrompt = null;
      state.setup.handoffProbe = null;
      renderSetupWizard();
      if (state.setup.step === 'choose') drawSetupChoiceCanvases();
      return;
    }

    renderSetupWizard();
    try {
      const [st, cat, cfgFetched, preProbe] = await Promise.all([
        invoke('get_setup_status'),
        state.embedderCatalog ? Promise.resolve(state.embedderCatalog) : invoke('get_embedder_catalog').catch(() => null),
        state.configOriginal ? Promise.resolve(state.configOriginal) : invoke('get_config_redacted').catch(() => null),
        state.setup.step === 'autonomous' ? invoke('boot_preflight').catch(() => null) : Promise.resolve(null),
      ]);
      state.setup.status = st;
      if (cat) state.embedderCatalog = cat;
      if (cfgFetched && !state.configOriginal) {
        state.configOriginal = cfgFetched;
        if (!state.configDraft) state.configDraft = JSON.parse(JSON.stringify(cfgFetched));
      }
      if (preProbe) state.setup.handoffProbe = preProbe;
      if (!state.setup.initDraft) {
        const cfg = state.configOriginal;
        const hasCfg = Boolean(cfg && cfg.exists);
        const sysTz = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
        const defaultAliases = hasCfg && cfg.user_aliases && cfg.user_aliases.length
          ? [...cfg.user_aliases]
          : uniqueValues(['user', st.os_username].filter(Boolean));
        const existingEmbed = embedPresetFromConfig(cfg, state.embedderCatalog);
        const initialEmbed = existingEmbed || (state.embedderCatalog && state.embedderCatalog.recommended_en) || 'balanced';
        state.setup.initDraft = {
          lineage_mode: 'multi-lineage',
          agent_id: (hasCfg && cfg.default_agent_id) ? cfg.default_agent_id : 'default',
          embed_model: initialEmbed,
          _initialEmbedModel: existingEmbed,
          user_aliases: defaultAliases,
          timezone: (hasCfg && cfg.timezone) || sysTz,
          watcher_enabled: hasCfg ? cfg.watcher_enabled : true,
          watcher_interval_secs: (hasCfg && cfg.watcher_interval_secs) || 120,
          force_config: false,
        };
      }
    } catch (err) {
      reportFault('SETUP STATUS FAILED')(err);
    }
    renderSetupWizard();
    if (state.setup.step === 'choose') drawSetupChoiceCanvases();
    if (state.setup.step === 'autonomous' && typeof state._startSplashAgentWatcherIfNeeded === 'function') {
      state._startSplashAgentWatcherIfNeeded();
    }
    if (state.setup.step === 'backfill' && !state.setup.discover && state.setup.status && state.setup.status.kiroku_bin) {
      runBackfillDiscover({ quiet: true });
    }
  }

  async function runSetupInit() {
    const s = state.setup;
    if (s.busy || !s.initDraft) return;
    const d = s.initDraft;
    const cleanAgent = sanitizeAgentSlug(d.agent_id) || (d.lineage_mode === 'single' ? '' : 'default');
    if (
      !cleanAgent
      || cleanAgent === 'group'
      || cleanAgent === 'user'
      || cleanAgent === 'raw_index'
      || (d.lineage_mode === 'single' && cleanAgent === 'default')
    ) {
      showToast(
        d.lineage_mode === 'single' && cleanAgent === 'default'
          ? 'Single-lineage mode requires a specific lineage ID (cannot be "default").'
          : 'Enter a valid lineage ID (group, user, and raw_index are reserved scopes).',
        true
      );
      return;
    }
    d.agent_id = cleanAgent;
    s.backfillMode = d.lineage_mode === 'single' ? 'single' : 'multi-lineage';
    s.backfillTarget = d.lineage_mode === 'single' ? cleanAgent : '';
    if (isFreshPreviewMode()) {
      if (s.status) s.status.db_exists = true;
      showToast('Preview mode: initialized Kiroku store & config.toml');
      s.step = 'harnesses';
      renderSetupWizard();
      return;
    }
    const hasExistingCfg = Boolean(
      (state.configOriginal && state.configOriginal.exists)
      || (s.status && s.status.config_exists)
    );
    const omitEmbed = hasExistingCfg && (
      d.embed_model === 'keep'
      || (d._initialEmbedModel && d.embed_model === d._initialEmbedModel)
    );
    const reqPayload = {
      agent_id: d.agent_id,
      ...(omitEmbed ? {} : { embed_model: d.embed_model }),
      user_aliases: d.user_aliases,
      timezone: d.timezone,
      watcher_enabled: d.watcher_enabled,
      watcher_interval_secs: d.watcher_interval_secs || 120,
      force_config: Boolean(d.force_config),
    };
    state.embedderDownloadProgress = null;
    s.initDownloading = true;
    s.busy = 'Initializing Kiroku store, config.toml & ONNX model…';
    renderSetupWizard();
    try {
      const res = await invoke('run_kiroku_init', { req: reqPayload });
      await invoke('daemon_control', { action: 'start' }).catch(() => null);
      const [nextSt, nextCfg, nextCat] = await Promise.all([
        invoke('get_setup_status'),
        invoke('get_config_redacted').catch(() => null),
        invoke('get_embedder_catalog').catch(() => null),
      ]);
      s.status = nextSt;
      if (nextCat) state.embedderCatalog = nextCat;
      if (nextCfg) {
        state.configOriginal = nextCfg;
        state.configDraft = JSON.parse(JSON.stringify(nextCfg));
        d._initialEmbedModel = embedPresetFromConfig(nextCfg, state.embedderCatalog);
      }
      await refreshAll();
      showToast(res.summary);
      s.step = 'harnesses';
    } catch (err) {
      reportFault('KIROKU INIT FAILED')(err);
    } finally {
      s.initDownloading = false;
      state.embedderDownloadProgress = null;
      s.busy = null;
      renderSetupWizard();
    }
  }

  async function runBackfillDiscover({ quiet = false } = {}) {
    const s = state.setup;
    if (s.busy || s.discovering) return;
    if (isFreshPreviewMode()) {
      if (!s.discover) s.discover = createFreshPreviewFixtures().discover;
      if (!quiet) {
        showToast(`Preview mode: scanned ${fmtNum(s.discover.total_turns)} sample turns across ${s.discover.harnesses.length} harnesses`);
      }
      renderSetupWizard();
      return;
    }
    s.discovering = true;
    s.busy = 'Scanning installed harnesses for historical transcripts…';
    renderSetupWizard();
    try {
      s.discover = await invoke('discover_backfill');
      if (!quiet) {
        showToast(`Discovered ${fmtNum(s.discover.total_turns)} turns across ${s.discover.harnesses.length} harness${s.discover.harnesses.length === 1 ? '' : 'es'}`);
      }
    } catch (err) {
      reportFault('TRANSCRIPT SCAN FAILED')(err);
    } finally {
      s.discovering = false;
      s.busy = null;
      renderSetupWizard();
    }
  }

  async function quickMapModelAlias(modelName, targetLineage) {
    const slug = targetLineage.trim().toLowerCase().replace(/[^a-z0-9_-]+/g, '-').replace(/^[-_]+|[-_]+$/g, '');
    if (isFreshPreviewMode()) {
      if (!slug || !state.setup.discover) return;
      const m = (state.setup.discover.models_discovered || []).find((x) => x.model_name === modelName);
      if (m) {
        m.resolved_lineage = slug;
        m.is_fallback = false;
      }
      recomputePreviewByAgent(state.setup.discover);
      showToast(`Preview mode: mapped ${modelName} → ${slug}`);
      renderSetupWizard();
      return;
    }
    if (!slug || !state.configOriginal) return;
    state.setup.busy = `Mapping ${modelName} → ${slug} in config.toml…`;
    renderSetupWizard();
    try {
      await invoke('save_config_patch', {
        req: {
          expected_sha256: state.configOriginal.config_sha256 || '',
          changes: [{ section: 'aliases', key: modelName.toLowerCase(), value: slug }],
          sleep_agents: null,
          reload_daemon: false,
        },
      });
      const cfg = await invoke('get_config_redacted');
      state.configOriginal = cfg;
      state.configDraft = JSON.parse(JSON.stringify(cfg));
      state.setup.discover = await invoke('discover_backfill');
      showToast(`Mapped ${modelName} → ${slug}`);
    } catch (err) {
      reportFault('ALIAS MAP FAILED')(err);
    } finally {
      state.setup.busy = null;
      renderSetupWizard();
    }
  }

  async function runBackfillExtract({ confirmedSingle = false } = {}) {
    const s = state.setup;
    if (s.busy) return;
    if (s.backfillMode === 'single' && !confirmedSingle) {
      s.confirmSingleAgent = true;
      renderSetupWizard();
      const box = document.querySelector('.single-agent-confirm');
      if (box) box.scrollIntoView({ block: 'nearest' });
      return;
    }
    s.confirmSingleAgent = false;
    if (isFreshPreviewMode()) {
      const disc = s.discover || createFreshPreviewFixtures().discover;
      const agents = s.backfillMode === 'single'
        ? [[s.backfillTarget || (s.initDraft && s.initDraft.agent_id) || 'default', disc.total_turns]]
        : (s.backfillTarget
          ? (disc.by_agent || []).filter(([ag]) => ag === s.backfillTarget)
          : (disc.by_agent || []));
      s.backfillResult = {
        summary: `Preview mode: generated ${agents.length} sample catch-up prompt(s)`,
        prompts: agents.map(([lineage, turns]) => ({
          lineage,
          turns,
          prompt_text: `# ${lineage.toUpperCase()} Historical Backfill Brief (Preview)\n\nRead your ${turns} imported sample turns and record key autobiographical episodes with \`kiroku_record(author_agent="${lineage}")\`.`,
        })),
      };
      showToast(s.backfillResult.summary);
      renderSetupWizard();
      return;
    }
    s.busy = s.backfillEmbed
      ? 'Extracting transcripts, indexing raw turns & computing ONNX embeddings…'
      : 'Extracting transcripts & generating per-lineage backfill briefs…';
    setLocalIndexing(s.backfillEmbed ? 'INDEXING & EMBEDDING' : 'INDEXING TRANSCRIPTS', true);
    renderSetupWizard();
    try {
      const res = await invoke('run_backfill_prepare', {
        req: {
          mode: s.backfillMode,
          target_agent: s.backfillTarget || null,
          embed: Boolean(s.backfillEmbed),
        },
      });
      s.backfillResult = res;
      s.status = await invoke('get_setup_status');
      await refreshAll();
      showToast(res.summary);
    } catch (err) {
      reportFault('BACKFILL PREPARE FAILED')(err);
    } finally {
      setLocalIndexing(null);
      s.busy = null;
      renderSetupWizard();
    }
  }

  function renderSetupWizard() {
    if (!setupOpen()) return;
    const s = state.setup;
    const st = s.status;
    const stepsNav = $('setup-steps');
    const titleEl = $('setup-modal-title');
    const hideSteps = s.step === 'autonomous' || s.step === 'choose';
    if (stepsNav) stepsNav.classList.toggle('hidden', hideSteps);
    if (titleEl) {
      titleEl.textContent = s.step === 'autonomous'
        ? 'AGENT HANDOFF'
        : 'KIROKU SETUP & BACKPROPAGATION';
    }
    const needsInitFirst = Boolean(!isFreshPreviewMode() && (!st || !st.db_exists));
    const GATED_STEPS = new Set(['harnesses', 'backfill', 'finish']);
    document.querySelectorAll('.setup-step').forEach((b) => {
      const stepId = b.dataset.step;
      const active = stepId === s.step;
      b.classList.toggle('active', active);
      if (stepId === 'choose') {
        b.classList.toggle('hidden', Boolean(bootSplash.inSplashOnboarding));
      }
      const locked = needsInitFirst && GATED_STEPS.has(stepId);
      b.disabled = Boolean(s.busy) || locked;
      b.title = locked ? 'Initialize Kiroku store first on 01 CONFIGURE' : '';
    });

    const body = $('setup-body');
    const footStatus = $('setup-foot-status');
    const footActions = $('setup-foot-actions');
    clear(body);
    clear(footActions);

    if (!st) {
      body.appendChild(el('div', 'empty-state', 'Probing Kiroku installation status…'));
      footStatus.textContent = '';
      return;
    }

    if (s.busy) {
      const bar = el('div', 'setup-busy');
      bar.append(el('span', 'pulse-dot online'), el('span', 'mono-bright', s.busy));
      if (s.initDownloading) {
        const chosenPreset = (s.initDraft && s.initDraft.embed_model) || 'balanced';
        const isOnnxPreset = chosenPreset !== 'none' && chosenPreset !== 'http' && chosenPreset !== 'keep';
        const cat = state.embedderCatalog;
        const alreadyInstalled = Boolean(
          cat && Array.isArray(cat.models)
          && cat.models.some((m) => m.preset === chosenPreset && m.installed)
        );
        if (state.embedderDownloadProgress || (isOnnxPreset && !alreadyInstalled)) {
          bar.appendChild(buildSetupDownloadMeterNode(chosenPreset));
        }
      }
      body.appendChild(bar);
    }

    if (!st.kiroku_bin && s.step !== 'choose' && s.step !== 'autonomous') {
      const warn = el('div', 'rigor-status-banner');
      warn.style.borderLeftColor = 'var(--orange)';
      const desc = el('div', 'mono-dim');
      appendInlineMd(desc, 'Install the `kiroku` server binary into `~/Kiroku/bin`, `~/.local/bin`, or `PATH` to run init, MCP apply, and backfill from Chronicle.');
      warn.append(el('div', 'mono-strong', 'KIROKU SERVER BINARY NOT FOUND'), desc);
      body.appendChild(warn);
    }

    footStatus.textContent = '';

    if (s.step === 'choose') {
      const isFreshPreview = Boolean(bootSplash.inSplashOnboarding && bootSplash.previewMode);
      const hasExisting = isFreshPreview ? false : Boolean(st.db_exists);
      const intro = el('div', 'setup-choose-intro');
      intro.append(
        el('div', 'mono-strong', hasExisting ? 'CHOOSE HOW TO CONFIGURE OR BACKPROPAGATE KIROKU' : 'WELCOME TO KIROKU CHRONICLE'),
        el('div', 'cfg-desc', hasExisting
          ? 'Hand the setup & backfill runbook to your primary AI agent, or walk through each step manually.'
          : 'Start fast by letting your primary AI agent run BOOTSTRAP.md, or configure everything step-by-step yourself.')
      );
      const grid = el('div', 'setup-choice-grid');

      const cardAuto = el('button', 'setup-choice-card choice-auto');
      cardAuto.type = 'button';
      const canvasAuto = el('canvas', 'setup-choice-canvas');
      canvasAuto.id = 'setup-canvas-auto';
      const autoBody = el('div', 'setup-choice-body');
      const autoHead = el('div', 'setup-choice-head');
      autoHead.append(el('span', 'setup-choice-title', 'AUTONOMOUS SETUP'));
      autoBody.append(
        autoHead,
        el('div', 'cfg-desc', 'Hand BOOTSTRAP.md + a tailored handoff prompt to your primary AI agent (Claude Code, Antigravity, Codex, Hermes, OpenCode…).'),
        el('div', 'setup-choice-cta', 'GENERATE AGENT HANDOFF →')
      );
      cardAuto.append(canvasAuto, autoBody);
      cardAuto.addEventListener('click', () => {
        s.step = 'autonomous';
        if (!isFreshPreview && !s.handoffProbe) {
          invoke('boot_preflight').then((p) => {
            if (p) {
              s.handoffProbe = p;
              if (setupOpen() && s.step === 'autonomous') renderSetupWizard();
            }
          }).catch(() => {});
        }
        if (typeof state._startSplashAgentWatcherIfNeeded === 'function') {
          state._startSplashAgentWatcherIfNeeded();
        }
        renderSetupWizard();
      });

      const cardHuman = el('button', 'setup-choice-card choice-human');
      cardHuman.type = 'button';
      const canvasHuman = el('canvas', 'setup-choice-canvas');
      canvasHuman.id = 'setup-canvas-human';
      const humanBody = el('div', 'setup-choice-body');
      const humanHead = el('div', 'setup-choice-head');
      humanHead.append(el('span', 'setup-choice-title', 'HUMAN SETUP'));
      humanBody.append(
        humanHead,
        el('div', 'cfg-desc', 'Configure store & embeddings, wire harnesses / Hermes plugin, and inspect model → lineage backfill mappings visually.'),
        el('div', 'setup-choice-cta', 'START MANUAL WIZARD →')
      );
      cardHuman.append(canvasHuman, humanBody);
      cardHuman.addEventListener('click', () => {
        stopSplashAgentWatcher();
        s.step = 'init';
        renderSetupWizard();
      });

      grid.append(cardAuto, cardHuman);
      body.append(intro, grid);

      const btnBackOrClose = el('button', 'mini-btn', bootSplash.inSplashOnboarding ? '← BACK' : 'CLOSE');
      btnBackOrClose.type = 'button';
      btnBackOrClose.addEventListener('click', closeSetupWizard);
      footActions.appendChild(btnBackOrClose);

      ensureAnimLoop();
      requestAnimationFrame(drawSetupChoiceCanvases);
      return;
    }

    if (s.step === 'autonomous') {
      const isFreshPreview = Boolean(bootSplash.inSplashOnboarding && bootSplash.previewMode);
      const effectiveSt = isFreshPreview
        ? { ...st, db_exists: false, episodes: 0, raw_turns: 0 }
        : st;
      const promptText = buildAutonomousBootstrapPrompt(effectiveSt);
      const g = el('div', 'cfg-group');
      const head = makeGroupTitle('AUTONOMOUS AGENT HANDOFF (`BOOTSTRAP.md`)');
      head.classList.add('with-action');
      const acts = el('div', 'reader-actions');
      const btnCopyMd = el('button', 'mini-btn', 'COPY FULL BOOTSTRAP.MD');
      btnCopyMd.type = 'button';
      btnCopyMd.addEventListener('click', () => copyText(st.bootstrap_md || '', 'BOOTSTRAP.MD'));
      acts.append(btnCopyMd);
      head.appendChild(acts);
      g.appendChild(head);
      g.appendChild(el('div', 'cfg-desc', 'Copy and paste this brief into your primary coding agent. Chronicle polls automatically every 2s and launches the moment your agent initializes the store and starts the daemon.'));
      g.appendChild(el('pre', 'prompt-preview auto-brief-pre', promptText));

      const probe = s.handoffProbe || null;
      const storeOk = isFreshPreview ? false : Boolean(probe ? probe.store_exists : st.db_exists);
      const daemonOk = isFreshPreview ? false : Boolean(probe && probe.daemon_online && probe.daemon_protocol >= 3);
      const allKnownHarnesses = wizardHarnesses();
      const detectedHarnesses = allKnownHarnesses.filter((h) => h.detected);
      const fallbackWiredCount = detectedHarnesses.filter((h) => h.mcp_wired).length;
      const wiredCount = isFreshPreview
        ? 0
        : (probe && Number.isFinite(probe.wired_harnesses_count)
          ? probe.wired_harnesses_count
          : fallbackWiredCount);
      const totalHarnesses = isFreshPreview
        ? detectedHarnesses.length
        : (probe && Number.isFinite(probe.detected_harnesses_count)
          ? probe.detected_harnesses_count
          : detectedHarnesses.length);
      const probingHarnesses = !isFreshPreview && !probe && !allKnownHarnesses.length;

      const tracker = el('div', 'handoff-tracker');
      const addBeacon = (label, stateCls, valText) => {
        const cell = el('div', 'handoff-cell');
        const l = el('span', 'handoff-cell-l');
        l.append(el('span', `handoff-dot ${stateCls}`), el('span', 'handoff-k', label));
        cell.append(l, el('span', `handoff-v ${stateCls}`, valText));
        tracker.appendChild(cell);
      };
      addBeacon('STORE', storeOk ? 'ok' : 'wait', storeOk ? 'INITIALIZED' : 'WAITING…');
      addBeacon('DAEMON', daemonOk ? 'ok' : 'wait', daemonOk ? (probe.daemon_pid ? `PID ${probe.daemon_pid}` : 'ONLINE') : 'WAITING…');
      addBeacon(
        'HARNESSES',
        probingHarnesses ? 'wait' : (wiredCount > 0 ? 'ok' : (totalHarnesses > 0 ? 'wait' : '')),
        probingHarnesses ? 'PROBING…' : (totalHarnesses ? `${wiredCount}/${totalHarnesses} WIRED` : 'NONE DETECTED')
      );
      g.appendChild(tracker);
      body.appendChild(g);

      footStatus.textContent = isFreshPreview
        ? '◌ Preview mode — close (← Back / Esc) to return to Splash Preview'
        : (storeOk && daemonOk
          ? '✓ Store & daemon ready'
          : '◌ Watching for agent init & daemon…');

      const btnBack = el('button', 'mini-btn', '← BACK');
      btnBack.type = 'button';
      btnBack.addEventListener('click', () => {
        stopSplashAgentWatcher();
        s.step = 'choose';
        renderSetupWizard();
      });
      const btnCheck = el('button', 'mini-btn', 'CHECK NOW');
      btnCheck.type = 'button';
      btnCheck.addEventListener('click', async () => {
        if (isFreshPreview) { showToast('Preview: polled boot_preflight()'); return; }
        const p = await invoke('boot_preflight').catch(() => null);
        s.handoffProbe = p;
        const ready = Boolean(p && p.store_exists && p.daemon_online && p.daemon_protocol >= 3);
        if (ready) {
          if (bootSplash.inSplashOnboarding) {
            closeSetupWizard();
            return;
          }
          showToast('Store & daemon detected ✓');
          closeSetupWizard();
          refreshAll();
          return;
        }
        renderSetupWizard();
        showToast(p && p.store_exists && p.daemon_online ? 'Daemon upgrade / proto v3 required…' : 'Still waiting for agent setup…');
      });
      const btnCopyMain = el('button', 'inv-btn', 'COPY AGENT PROMPT');
      btnCopyMain.type = 'button';
      btnCopyMain.addEventListener('click', () => copyText(promptText, 'AUTONOMOUS SETUP PROMPT'));
      footActions.append(btnBack, btnCheck, btnCopyMain);
      return;
    }

    if (s.step === 'init') {
      const d = s.initDraft || {
        lineage_mode: 'multi-lineage', agent_id: 'default', embed_model: 'balanced',
        user_aliases: ['user'], timezone: 'UTC',
        watcher_enabled: true, watcher_interval_secs: 120, force_config: false,
      };
      if (!d.lineage_mode) d.lineage_mode = 'multi-lineage';
      s.initDraft = d;

      const g = el('div', 'cfg-group');
      g.appendChild(makeGroupTitle('IDENTITY, LINEAGES & EMBEDDINGS'));
      g.appendChild(makeRow(
        'Lineage Architecture',
        'Voice-isolated memory per AI model lineage, or one shared identity across every model.',
        makeSelect(
          [
            { value: 'multi-lineage', label: 'MULTI-LINEAGE (RECOMMENDED)', sub: 'Separate self_core & voice per AI model', color: token('cyan') },
            { value: 'single', label: 'SINGLE LINEAGE', sub: 'One shared agent_id across all models', color: token('orange') },
          ],
          d.lineage_mode,
          (v) => {
            d.lineage_mode = v;
            s.backfillMode = v === 'single' ? 'single' : 'multi-lineage';
            if (v === 'single') {
              if (!d.agent_id || d.agent_id === 'default') {
                const firstProbed = wizardHarnesses()
                  .flatMap((h) => Array.isArray(h.available_lineages) ? h.available_lineages : [])
                  .map((x) => sanitizeAgentSlug(x))
                  .find((x) => x && x !== 'default' && !NON_AGENTS.has(x));
                d.agent_id = firstProbed || 'opus';
              }
              s.backfillTarget = d.agent_id;
            } else {
              s.backfillTarget = '';
            }
            renderSetupWizard();
          },
          { searchable: false }
        )
      ));

      const probedAgentIds = wizardHarnesses()
        .flatMap((h) => Array.isArray(h.available_lineages) ? h.available_lineages : [])
        .map((x) => sanitizeAgentSlug(x))
        .filter((x) => x && x !== 'default' && !NON_AGENTS.has(x));
      const candidateIds = uniqueValues([
        d.agent_id && d.agent_id !== 'default' ? d.agent_id : '',
        ...probedAgentIds,
        ...wizardLineageOptions(d.agent_id).map((o) => o.value),
        'opus', 'neon', 'sonnet', 'codex', 'grok', 'qwen',
      ]).filter((id) => id && id !== 'default' && !NON_AGENTS.has(id.toLowerCase()));
      const agentOpts = [
        ...(d.lineage_mode === 'multi-lineage'
          ? [{ value: 'default', label: 'UNASSIGNED (DEFAULT)', sub: 'Per-harness lineages wired on Step 2 / 4' }]
          : []),
        ...candidateIds.map((id) => {
          const disp = lineageNameFor(id);
          return {
            value: id,
            label: disp.toUpperCase(),
            sub: disp.toLowerCase() === id.toLowerCase() ? '' : id,
            color: colorFor(id),
            agentId: id,
          };
        }),
      ];
      const activeSelectVal = agentOpts.some((o) => o.value === d.agent_id)
        ? d.agent_id
        : (agentOpts[0] ? agentOpts[0].value : 'default');
      const agentCtrl = el('div', 'setup-lineage-inline');
      const customAgInp = el('input', 'tact-input map-mini-inp');
      customAgInp.placeholder = 'or custom slug…';
      customAgInp.value = agentOpts.some((o) => o.value === d.agent_id) ? '' : (d.agent_id || '');
      const agSel = makeSelect(
        agentOpts,
        activeSelectVal,
        (v) => {
          d.agent_id = v;
          customAgInp.value = '';
          if (d.lineage_mode === 'single') s.backfillTarget = v;
        },
        { searchable: agentOpts.length > 8 }
      );
      customAgInp.addEventListener('change', () => {
        const clean = sanitizeAgentSlug(customAgInp.value);
        d.agent_id = customAgInp.value.trim() ? clean : activeSelectVal;
        if (d.lineage_mode === 'single') {
          s.backfillTarget = (clean && !NON_AGENTS.has(clean)) ? clean : '';
        }
        if (clean && !NON_AGENTS.has(clean)) {
          renderSetupWizard();
        }
      });
      customAgInp.addEventListener('input', () => {
        const clean = sanitizeAgentSlug(customAgInp.value);
        d.agent_id = customAgInp.value.trim() ? clean : activeSelectVal;
        if (d.lineage_mode === 'single') {
          s.backfillTarget = (clean && !NON_AGENTS.has(clean)) ? clean : '';
        }
      });
      agentCtrl.append(agSel, customAgInp);
      g.appendChild(makeRow(
        d.lineage_mode === 'single'
          ? 'Primary Lineage ID (`defaults.agent_id`)'
          : 'Fallback / Primary Lineage (`defaults.agent_id`)',
        d.lineage_mode === 'single'
          ? 'All sessions and harnesses write under this single agent_id.'
          : 'Used only when an MCP client omits KIROKU_AGENT_ID.',
        agentCtrl
      ));
      if (d.lineage_mode === 'single') {
        const warn = el('div', 'single-agent-warn');
        warn.append(
          el('div', 'mono-strong', 'SINGLE-LINEAGE MODE'),
          el('div', 'cfg-desc', 'Merging distinct models under one agent_id disables per-model self_core voice isolation and sibling attribution.')
        );
        g.appendChild(warn);
      }

      g.appendChild(makeRow(
        'Your Names / User Aliases (`user.aliases`)',
        'Names agents use to refer to you in facts & user profile memory.',
        makeTagAutocomplete(d.user_aliases, ['user', st.os_username].filter(Boolean), 'Add alias…', (next) => { d.user_aliases = next; })
      ));
      g.appendChild(makeRow(
        'Local Timezone (`defaults.timezone`)',
        'Sets local dates for episodes and daily chapters.',
        makeSelect(timezoneOptions(d.timezone), d.timezone, (v) => { d.timezone = v; }, { searchable: true })
      ));
      const cat = state.embedderCatalog;
      const rec = (cat && cat.recommended_en) || 'balanced';
      const cfgCur = state.configOriginal;
      const embedOpts = [];
      if (cfgCur && cfgCur.exists && d._initialEmbedModel === 'http') {
        embedOpts.push({
          value: 'http',
          label: `HTTP ENDPOINT · ${cfgCur.embedder_http_url || 'CONFIGURED'}`,
          sub: 'KEEP EXISTING CONFIG',
        });
      } else if (cfgCur && cfgCur.exists && d._initialEmbedModel === 'keep') {
        embedOpts.push({
          value: 'keep',
          label: `CUSTOM ONNX · ${shortEmbedderModel(cfgCur.embedder_model) || cfgCur.embedder_model}`,
          sub: 'KEEP EXISTING CONFIG',
        });
      }
      embedOpts.push(
        { value: 'balanced', label: 'BALANCED · bge-base-en-v1.5', sub: rec === 'balanced' ? 'RECOMMENDED · 110 MB' : '768D · 110 MB' },
        { value: 'fast', label: 'FAST · bge-small-en-v1.5', sub: rec === 'fast' ? 'RECOMMENDED · 67 MB' : '384D · 67 MB' },
        { value: 'multilingual', label: 'MULTILINGUAL · Arctic v2 (256D MRL)', sub: 'CJK + EN · 328 MB' },
        { value: 'heavy', label: 'HEAVY · bge-m3 (1024D)', sub: '586 MB · >=32 GB FREE' },
        { value: 'none', label: 'FTS5 ONLY (SKIP MODEL)', sub: '0 MB · INSTANT START' },
      );
      g.appendChild(makeRow(
        'Embedding Model Tier',
        'Local semantic search model (verified on download).',
        makeSelect(embedOpts, d.embed_model, (v) => { d.embed_model = v; }, { searchable: false })
      ));
      g.appendChild(makeRow(
        'Background Transcript Watcher',
        'Incrementally indexes active harness chats inside the shared daemon.',
        makeToggle(d.watcher_enabled, (v) => { d.watcher_enabled = v; })
      ));
      body.appendChild(g);

      const canAdvance = isFreshPreviewMode() || Boolean(st.db_exists);
      const btnBack = el('button', 'mini-btn', '← BACK');
      btnBack.type = 'button';
      btnBack.addEventListener('click', () => {
        s.step = 'choose';
        renderSetupWizard();
      });
      const btnRun = el('button', canAdvance ? 'mini-btn' : 'inv-btn', st.db_exists ? 'RE-RUN INIT' : 'INITIALIZE KIROKU');
      btnRun.type = 'button';
      btnRun.disabled = Boolean(s.busy) || !st.kiroku_bin;
      btnRun.addEventListener('click', runSetupInit);
      footActions.append(btnBack, btnRun);
      if (canAdvance) {
        const btnNext = el('button', 'inv-btn', 'NEXT: HARNESSES →');
        btnNext.type = 'button';
        btnNext.disabled = Boolean(s.busy);
        btnNext.addEventListener('click', () => { s.step = 'harnesses'; renderSetupWizard(); });
        footActions.appendChild(btnNext);
      }
    } else if (s.step === 'harnesses') {
      const isFreshPreview = isFreshPreviewMode();
      const cfgOrig = isFreshPreview ? null : state.configOriginal;
      const g = el('div', 'cfg-group');
      const head = makeGroupTitle('DETECTED HARNESSES & PLUGINS');
      head.classList.add('with-action');
      const btnCustom = el('button', 'mini-btn' + (s.customHarnessOpen ? ' active' : ''), s.customHarnessOpen ? 'CLOSE CUSTOM' : '+ CUSTOM HARNESS');
      btnCustom.type = 'button';
      btnCustom.addEventListener('click', () => {
        s.customHarnessOpen = !s.customHarnessOpen;
        renderSetupWizard();
      });
      const btnSync = el('button', 'mini-btn', 'SYNC SKILLS & PLUGINS');
      btnSync.type = 'button';
      btnSync.disabled = Boolean(s.busy) || !st.kiroku_bin;
      btnSync.addEventListener('click', () => runSyncHarnesses(true));
      const btnAll = el('button', 'mini-btn accent', 'WIRE ALL');
      btnAll.type = 'button';
      btnAll.disabled = Boolean(s.busy) || !st.kiroku_bin;
      btnAll.addEventListener('click', () => applySelectedHarnessMcp('all'));
      const actWrap = el('div', 'reader-actions');
      actWrap.append(btnCustom, btnSync, btnAll);
      head.appendChild(actWrap);
      g.appendChild(head);

      // Custom / unlisted MCP-compatible harness wiring panel (Generic MCP default + Windsurf, Zed, Cline, Claude Desktop)
      if (s.customHarnessOpen) {
        const ch = s.customHarness;
        const isWin = state.platform === 'windows';
        const isMac = state.platform === 'macos';
        const CUSTOM_PRESETS = [
          { id: 'generic', label: 'Generic MCP', path: '', key: 'mcpServers', budget: 16384 },
          { id: 'windsurf', label: 'Windsurf', path: '~/.codeium/windsurf/mcp_config.json', key: 'mcpServers', budget: 16384 },
          { id: 'zed', label: 'Zed', path: isWin ? '%APPDATA%\\Zed\\settings.json' : '~/.config/zed/settings.json', key: 'context_servers', budget: 16384 },
          {
            id: 'cline',
            label: 'Cline / Roo',
            path: isMac
              ? '~/Library/Application Support/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json'
              : (isWin
                ? '%APPDATA%\\Code\\User\\globalStorage\\saoudrizwan.claude-dev\\settings\\cline_mcp_settings.json'
                : '~/.config/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json'),
            key: 'mcpServers',
            budget: 16384,
          },
          {
            id: 'claude_desktop',
            label: 'Claude Desktop',
            path: isMac
              ? '~/Library/Application Support/Claude/claude_desktop_config.json'
              : (isWin
                ? '%APPDATA%\\Claude\\claude_desktop_config.json'
                : '~/.config/Claude/claude_desktop_config.json'),
            key: 'mcpServers',
            budget: 16384,
          },
        ];
        const panel = el('div', 'custom-harness-panel');
        const pRow = el('div', 'custom-harness-presets');
        pRow.appendChild(el('span', 'meta-k', 'PRESET'));
        CUSTOM_PRESETS.forEach((p) => {
          const b = el('button', 'mini-btn' + (ch.preset === p.id ? ' active' : ''), p.label);
          b.type = 'button';
          b.addEventListener('click', () => {
            ch.preset = p.id;
            ch.configPath = p.path;
            ch.containerKey = p.key;
            ch.budget = p.budget;
            renderSetupWizard();
          });
          pRow.appendChild(b);
        });
        panel.appendChild(pRow);

        const cGrid = el('div', 'custom-harness-grid');
        const pathField = el('div', 'custom-harness-field span-2');
        pathField.appendChild(el('span', 'meta-k', 'TARGET MCP CONFIG JSON (OPTIONAL — FOR 1-CLICK MERGE)'));
        const pathInp = el('input', 'tact-input');
        pathInp.placeholder = 'Leave blank to copy JSON manually, or enter path (e.g. ~/.config/my-agent/mcp.json)';
        pathInp.value = ch.configPath || '';
        pathField.appendChild(pathInp);

        const keyField = el('div', 'custom-harness-field');
        keyField.appendChild(el('span', 'meta-k', 'CONFIG FORMAT'));
        keyField.appendChild(makeSelect(
          [
            { value: 'mcpServers', label: 'mcpServers (Standard MCP)' },
            { value: 'context_servers', label: 'context_servers (Zed)' },
            { value: 'mcp', label: 'mcp (OpenCode)' },
          ],
          ch.containerKey || 'mcpServers',
          (v) => { ch.containerKey = v; renderSetupWizard(); },
          { searchable: false }
        ));

        const agField = el('div', 'custom-harness-field');
        agField.appendChild(el('span', 'meta-k', 'DEFAULT LINEAGE (OPTIONAL)'));
        const customAgentOpts = [
          { value: '', label: 'INHERIT MASTER DEFAULT', sub: 'omit KIROKU_AGENT_ID' },
          ...wizardLineageOptions(ch.agentId || ''),
        ];
        agField.appendChild(makeSelect(
          customAgentOpts,
          ch.agentId || '',
          (v) => { ch.agentId = v; renderSetupWizard(); },
          { searchable: customAgentOpts.length > 8 }
        ));

        const trField = el('div', 'custom-harness-field span-2');
        trField.appendChild(el('span', 'meta-k', 'TRANSCRIPT FOLDER (OPTIONAL — AUTO-WATCHED FOR BACKFILL & MEMORY)'));
        const trInp = el('input', 'tact-input');
        trInp.placeholder = '~/.my-agent/sessions (JSONL / JSON / Markdown logs)';
        trInp.value = ch.transcriptDir || '';
        trField.appendChild(trInp);

        cGrid.append(pathField, keyField, agField, trField);
        panel.appendChild(cGrid);

        const binPath = st.kiroku_bin || 'kiroku';
        const dataDir = st.data_dir || '~/.local/share/kiroku';
        const agVal = (ch.agentId || '').trim();
        const budVal = String(ch.budget || 16384);
        const envObj = agVal
          ? { KIROKU_AGENT_ID: agVal, KIROKU_BRIEF_BUDGET: budVal }
          : { KIROKU_BRIEF_BUDGET: budVal };
        const snippetObj = ch.containerKey === 'context_servers'
          ? { context_servers: { kiroku: { command: { path: binPath, args: ['--data-dir', dataDir, 'mcp'], env: envObj } } } }
          : ch.containerKey === 'mcp'
            ? { mcp: { kiroku: { type: 'local', command: [binPath, '--data-dir', dataDir, 'mcp'], environment: envObj, enabled: true } } }
            : { mcpServers: { kiroku: { command: binPath, args: ['--data-dir', dataDir, 'mcp'], env: envObj } } };
        const snippetText = JSON.stringify(snippetObj, null, 2);
        panel.appendChild(el('pre', 'custom-harness-code', snippetText));

        const cFoot = el('div', 'custom-harness-foot');
        const cHint = el('span', 'mono-dim', '');
        const cActs = el('div', 'reader-actions');
        const btnCopyJson = el('button', 'mini-btn', 'COPY JSON');
        btnCopyJson.type = 'button';
        btnCopyJson.addEventListener('click', () => copyText(snippetText, 'CUSTOM MCP JSON'));
        const btnWireCustom = el('button', 'mini-btn accent', 'WIRE & SAVE');
        btnWireCustom.type = 'button';

        const syncCustomWireState = () => {
          const hasPath = Boolean((ch.configPath || '').trim());
          const hasTr = Boolean((ch.transcriptDir || '').trim());
          const canWrite = hasPath || hasTr;
          btnWireCustom.disabled = Boolean(s.busy) || !canWrite;
          btnWireCustom.dataset.tip = canWrite
            ? ''
            : 'Enter a target MCP config path or transcript folder to save automatically, or use COPY JSON.';
          cHint.textContent = hasPath
            ? `Merges kiroku into ${ch.configPath.trim()} (creates .bak backup)`
            : (hasTr
              ? `Registers ${ch.transcriptDir.trim()} for transcript watching`
              : 'Copy this JSON into your MCP client config, or enter a path above for 1-click merge.');
        };
        pathInp.addEventListener('input', () => { ch.configPath = pathInp.value; syncCustomWireState(); });
        trInp.addEventListener('input', () => { ch.transcriptDir = trInp.value; syncCustomWireState(); });
        syncCustomWireState();

        btnWireCustom.addEventListener('click', async () => {
          if (isFreshPreview) {
            ch.transcriptDir = '';
            showToast('Preview mode: saved custom MCP harness configuration');
            renderSetupWizard();
            return;
          }
          s.busy = 'Wiring custom MCP harness…';
          renderSetupWizard();
          try {
            const res = await invoke('apply_custom_mcp_json', {
              req: {
                config_path: (ch.configPath || '').trim() || null,
                container_key: ch.containerKey || 'mcpServers',
                agent_id: agVal,
                budget: ch.budget || 16384,
                extra_transcript_dir: (ch.transcriptDir || '').trim() || null,
              },
            });
            ch.transcriptDir = '';
            showToast(res.summary);
            const stNext = await invoke('get_setup_status').catch(() => null);
            if (stNext) state.setup.status = stNext;
            await refreshAll();
          } catch (err) {
            reportFault('CUSTOM HARNESS FAILED')(err);
          } finally {
            s.busy = null;
            renderSetupWizard();
          }
        });
        cActs.append(btnCopyJson, btnWireCustom);
        cFoot.append(cHint, cActs);
        panel.appendChild(cFoot);
        g.appendChild(panel);
      }

      // Per-harness [paths] override specs for uncommon install / session locations
      const HARNESS_PATH_SPEC = {
        claude: [{ key: 'claude_projects_dir', field: 'paths_claude_projects_dir', label: 'Claude Projects Dir', ph: '~/.claude/projects', list: false }],
        antigravity: [
          { key: 'antigravity_dirs', field: 'paths_antigravity_dirs', label: 'Antigravity Brain Dirs', ph: '~/.gemini/antigravity', list: true },
        ],
        codex: [{ key: 'codex_sessions_dir', field: 'paths_codex_sessions_dir', label: 'Codex Sessions Dir', ph: '~/.codex/sessions', list: false }],
        cursor: [{ key: 'cursor_dir', field: 'paths_cursor_dir', label: 'Cursor User Dir', ph: '~/Library/Application Support/Cursor/User', list: false }],
        opencode: [{ key: 'opencode_db_path', field: 'paths_opencode_db_path', label: 'OpenCode SQLite DB', ph: '~/.local/share/opencode/opencode.db', list: false }],
        hermes: [
          { key: 'hermes_profiles', field: 'paths_hermes_profiles', label: 'Hermes Profiles Allowlist', ph: 'Add profile name…', list: true },
          { key: 'hermes_state_db', field: 'paths_hermes_state_db', label: 'Hermes Root state.db Override', ph: '~/.hermes/state.db', hint: 'Leave blank for default ~/.hermes/state.db, or set /dev/null to ignore root and watch only the named profiles above.', list: false },
        ],
        grok: [{ key: 'grok_sessions_dir', field: 'paths_grok_sessions_dir', label: 'Grok Sessions Dir', ph: '~/.grok/sessions', list: false }],
        omp: [{ key: 'pi_omp_dirs', field: 'paths_pi_omp_dirs', label: 'Pi / OMP Session Dirs', ph: '~/.omp/agent/sessions', list: true }],
        t3: [{ key: 't3_userdata_dir', field: 'paths_t3_userdata_dir', label: 'T3 Code Userdata Dir', ph: '~/.t3/userdata', list: false }],
        herdr: [{ key: 'extra_transcript_dirs', field: 'paths_extra_transcript_dirs', label: 'Exported Herdr / Extra Transcript Dirs', ph: '~/exported-herdr-logs', list: true }],
      };

      const harnesses = wizardHarnesses();
      if (!harnesses.length) {
        g.appendChild(el('div', 'mono-dim', 'Initialize Kiroku first to inspect detected harnesses.'));
      } else {
        const list = el('div', 'setup-harness-list');
        harnesses.forEach((h) => {
          const pathSpecs = HARNESS_PATH_SPEC[h.slug] || [];
          const hasOverride = Boolean(cfgOrig && pathSpecs.some((sp) => {
            const v = cfgOrig[sp.field];
            return Array.isArray(v) ? v.length > 0 : Boolean(v);
          }));
          const isEditingPaths = s.editHarnessSlug === h.slug;

          const row = el('div', 'drive-row');
          const left = el('div', 'lbar-ident');
          const isOrch = h.kind === 'orchestrator';
          left.append(
            makeHarnessBadge(h.slug, 22),
            el('span', 'mono-strong', h.name),
            ...(isOrch ? [el('span', 'orch-pill', 'ORCHESTRATOR')] : []),
            el('span', 'mono-dim', h.detected ? 'detected' : 'not found')
          );
          const right = el('div', 'drive-row-actions');
          const isHermes = h.slug === 'hermes';
          right.appendChild(el('span', h.mcp_wired ? 'wired-pill' : 'pin-pill',
            h.mcp_wired
              ? (isOrch ? 'INHERITED ✓' : isHermes ? 'PLUGIN ✓' : 'WIRED ✓')
              : (isOrch ? 'WIRE CLIS' : 'NOT WIRED')));
          if (pathSpecs.length && cfgOrig) {
            const btnPath = el('button', 'mini-btn' + (isEditingPaths ? ' active' : ''));
            btnPath.type = 'button';
            btnPath.append(el('span', '', 'PATHS'));
            if (hasOverride) btnPath.appendChild(el('span', 'path-ov-dot'));
            btnPath.title = 'Configure custom install or transcript paths in config.toml';
            btnPath.addEventListener('click', () => {
              s.editHarnessSlug = isEditingPaths ? null : h.slug;
              renderSetupWizard();
            });
            right.appendChild(btnPath);
          } else {
            right.appendChild(el('span', ''));
          }
          if (APPLY_HARNESSES.has(h.slug)) {
            const btnLabel = isHermes
              ? (h.mcp_wired ? 'SYNC PLUGIN' : 'INSTALL PLUGIN')
              : (h.mcp_wired ? 'RE-APPLY' : 'APPLY MCP');
            const btn = el('button', 'mini-btn', btnLabel);
            btn.type = 'button';
            btn.disabled = Boolean(s.busy) || !st.kiroku_bin;
            btn.addEventListener('click', () => applySelectedHarnessMcp(h.slug));
            right.appendChild(btn);
          } else {
            const btn = el('button', 'mini-btn', 'COPY CFG');
            btn.type = 'button';
            btn.addEventListener('click', () => copyText(buildHarnessPreview(h).config, `${h.name} CONFIG`));
            right.appendChild(btn);
          }
          row.append(left, right);
          list.appendChild(row);

          if (isEditingPaths && cfgOrig && pathSpecs.length) {
            const drawer = el('div', 'harness-path-drawer');
            const draftVals = {};
            pathSpecs.forEach((sp) => {
              const cur = cfgOrig[sp.field];
              draftVals[sp.key] = sp.list ? [...(cur || [])] : (cur || '');
              const f = el('div', 'custom-harness-field');
              f.appendChild(el('span', 'meta-k', `${sp.label.toUpperCase()} (paths.${sp.key})`));
              if (sp.list) {
                f.appendChild(makePathListEditor(draftVals[sp.key], { placeholder: sp.ph, emptyText: 'Using auto-detected defaults.' }, (next) => { draftVals[sp.key] = next; }));
              } else {
                const inp = el('input', 'tact-input');
                inp.placeholder = `${sp.ph} (empty = auto-detect)`;
                inp.value = draftVals[sp.key];
                inp.addEventListener('input', () => { draftVals[sp.key] = inp.value; });
                f.appendChild(inp);
                if (sp.hint) f.appendChild(el('div', 'harness-path-hint', sp.hint));
              }
              drawer.appendChild(f);
            });
            const dActs = el('div', 'reader-actions');
            const btnSaveP = el('button', 'mini-btn accent', 'SAVE PATHS & RELOAD');
            btnSaveP.type = 'button';
            btnSaveP.disabled = Boolean(s.busy);
            btnSaveP.addEventListener('click', async () => {
              s.busy = `Saving ${h.name} paths…`;
              renderSetupWizard();
              try {
                const changes = pathSpecs.map((sp) => {
                  const val = draftVals[sp.key];
                  return {
                    section: 'paths',
                    key: sp.key,
                    value: sp.list ? val : (String(val || '').trim() || null),
                  };
                });
                await invoke('save_config_patch', {
                  req: {
                    expected_sha256: state.configOriginal.config_sha256,
                    changes,
                    sleep_agents: null,
                    reload_daemon: true,
                  },
                });
                s.editHarnessSlug = null;
                s.discover = null;
                await refreshAll();
                showToast(`Updated ${h.name} paths in config.toml`);
              } catch (err) {
                reportFault('SAVE PATHS FAILED')(err);
              } finally {
                s.busy = null;
                renderSetupWizard();
              }
            });
            const btnCancelP = el('button', 'mini-btn', 'CANCEL');
            btnCancelP.type = 'button';
            btnCancelP.addEventListener('click', () => { s.editHarnessSlug = null; renderSetupWizard(); });
            dActs.append(btnCancelP, btnSaveP);
            drawer.appendChild(dActs);
            list.appendChild(drawer);
          }
        });
        g.appendChild(list);
      }

      // Show any custom [paths] extra_transcript_dirs registered for unlisted harnesses
      const extraDirs = (cfgOrig && cfgOrig.paths_extra_transcript_dirs) || [];
      if (extraDirs.length) {
        const exBox = el('div', 'cfg-group');
        exBox.appendChild(makeGroupTitle('CUSTOM TRANSCRIPT DIRECTORIES (`[paths].extra_transcript_dirs`)'));
        extraDirs.forEach((dirPath) => {
          const row = el('div', 'drive-row');
          row.appendChild(appendBreakable(el('span'), dirPath));
          const rm = el('button', 'mini-btn danger', 'REMOVE');
          rm.type = 'button';
          rm.disabled = Boolean(s.busy);
          rm.addEventListener('click', async () => {
            s.busy = 'Removing custom transcript dir…';
            renderSetupWizard();
            try {
              const next = extraDirs.filter((x) => x !== dirPath);
              await invoke('save_config_patch', {
                req: {
                  expected_sha256: state.configOriginal.config_sha256,
                  changes: [{ section: 'paths', key: 'extra_transcript_dirs', value: next }],
                  sleep_agents: null,
                  reload_daemon: true,
                },
              });
              s.discover = null;
              await refreshAll();
              showToast('Removed custom transcript directory');
            } catch (err) {
              reportFault('REMOVE PATH FAILED')(err);
            } finally {
              s.busy = null;
              renderSetupWizard();
            }
          });
          row.appendChild(rm);
          exBox.appendChild(row);
        });
        body.append(g, exBox);
      } else {
        body.appendChild(g);
      }

      const btnBack = el('button', 'mini-btn', '← CONFIGURE');
      btnBack.type = 'button';
      btnBack.addEventListener('click', () => { s.step = 'init'; renderSetupWizard(); });
      const btnNext = el('button', 'inv-btn', 'NEXT: BACKFILL HISTORY →');
      btnNext.type = 'button';
      btnNext.addEventListener('click', () => {
        s.step = 'backfill';
        renderSetupWizard();
        if (!s.discover && st.kiroku_bin) runBackfillDiscover({ quiet: true });
      });
      footActions.append(btnBack, btnNext);
    } else if (s.step === 'backfill') {
      const isFreshPreview = isFreshPreviewMode();
      if (!s.discover && !s.discovering && !s.busy && st.kiroku_bin) {
        // runBackfillDiscover sets s.discovering + s.busy and renders cleanly once; return here
        // so this outer render never appends a duplicate second copy of the backfill pane!
        runBackfillDiscover({ quiet: true });
        return;
      }
      body.appendChild(el('div', 'cfg-desc',
        'Import your past AI chat history into Kiroku and generate a personal catch-up prompt for each AI lineage so they can write their own memories in their own voice.'));

      const gScan = el('div', 'cfg-group');
      const scanHead = makeGroupTitle('DISCOVERED TRANSCRIPTS & LINEAGE ROUTING');
      scanHead.classList.add('with-action');
      const scanActs = el('div', 'reader-actions');
      const unmappedModels = (s.discover && s.discover.models_discovered || []).filter((m) => m.is_fallback && m.model_name);
      if (unmappedModels.length) {
        const btnAutoMap = el('button', 'mini-btn accent', `AUTO-ASSIGN UNMAPPED (${unmappedModels.length})`);
        btnAutoMap.type = 'button';
        btnAutoMap.disabled = Boolean(s.busy) || (!isFreshPreview && !state.configOriginal);
        btnAutoMap.addEventListener('click', async () => {
          if (isFreshPreview) {
            unmappedModels.forEach((m) => {
              const tail = String(m.model_name).split('/').pop().replace(/^~/, '').toLowerCase();
              const base = tail.split(/[-_:.\s]+/).filter(Boolean)[0] || 'custom';
              const slug = base.replace(/[^a-z0-9_]/g, '').slice(0, 20) || 'custom';
              m.resolved_lineage = slug;
              m.is_fallback = false;
            });
            recomputePreviewByAgent(s.discover);
            showToast(`Preview mode: auto-assigned ${unmappedModels.length} model alias(es)`);
            renderSetupWizard();
            return;
          }
          s.busy = `Auto-assigning ${unmappedModels.length} unmapped model(s)…`;
          renderSetupWizard();
          try {
            const changes = [];
            unmappedModels.forEach((m) => {
              const tail = String(m.model_name).split('/').pop().replace(/^~/, '').toLowerCase();
              const base = tail.split(/[-_:.\s]+/).filter(Boolean)[0] || 'custom';
              const slug = base.replace(/[^a-z0-9_]/g, '').slice(0, 20) || 'custom';
              changes.push({ section: 'aliases', key: m.model_name, value: slug });
            });
            await invoke('save_config_patch', {
              req: {
                expected_sha256: state.configOriginal.config_sha256 || '',
                changes,
                sleep_agents: null,
                reload_daemon: false,
              },
            });
            const cfg = await invoke('get_config_redacted');
            state.configOriginal = cfg;
            if (state.configDraft) Object.assign(state.configDraft, JSON.parse(JSON.stringify(cfg)));
            s.discover = await invoke('discover_backfill');
            showToast(`Assigned ${changes.length} best-guess lineage alias(es)`);
          } catch (err) {
            reportFault('AUTO-ASSIGN FAILED')(err);
          } finally {
            s.busy = null;
            renderSetupWizard();
          }
        });
        scanActs.appendChild(btnAutoMap);
      }
      const btnScan = el('button', 'mini-btn', 'RE-SCAN');
      btnScan.type = 'button';
      btnScan.disabled = Boolean(s.busy) || !st.kiroku_bin;
      btnScan.addEventListener('click', () => runBackfillDiscover({ quiet: false }));
      scanActs.appendChild(btnScan);
      scanHead.appendChild(scanActs);
      gScan.appendChild(scanHead);
      gScan.appendChild(el('div', 'cfg-desc',
        'Kiroku scans your installed harnesses automatically and assigns each model to its best-guess lineage out of the gate. Keep the defaults or click REMAP on any model to merge, split, or name a new lineage.'));

      if (s.discover) {
        const disc = s.discover;
        const HARNESS_META = {
          antigravity: ['Antigravity', 'agy'],
          t3_statev2: ['T3 Code', 't3'],
          claude_code: ['Claude Code', 'claude'],
          codex: ['Codex', 'codex'],
          hermes: ['Hermes', 'hermes'],
          opencode: ['OpenCode', 'opencode'],
          grok: ['Grok', 'grok'],
          cursor: ['Cursor', 'cursor'],
          pi_omp: ['Pi / OMP', 'omp'],
        };
        const hStrip = el('div', 'harness-stats-bar');
        hStrip.appendChild(el('span', 'harness-total-metric', `${fmtNum(disc.total_turns)} TURNS`));
        const hItems = el('div', 'harness-stat-items');
        disc.harnesses.forEach(([h, n]) => {
          const [label, iconSlug] = HARNESS_META[h] || [h.replace(/_/g, ' '), null];
          const item = el('span', 'harness-stat-item');
          if (iconSlug) item.appendChild(makeHarnessBadge(iconSlug, 15));
          item.append(el('span', 'harness-stat-name', label), el('span', 'harness-stat-num', fmtNum(n)));
          hItems.appendChild(item);
        });
        hStrip.appendChild(hItems);
        gScan.appendChild(hStrip);

        if (disc.by_agent && disc.by_agent.length) {
          const lbar = el('div', 'lineage-pill-strip');
          disc.by_agent.forEach(([ag, n]) => {
            const c = colorFor(ag);
            const chip = el('span', 'lineage-stat-pill');
            chip.style.borderLeftColor = c;
            const lbl = el('span', 'lineage-stat-name', displayNameFor(ag).toUpperCase());
            lbl.style.color = c;
            chip.append(makeAgentAvatar(ag, { size: 18 }), lbl, el('span', 'lineage-stat-num', fmtNum(n)));
            lbar.appendChild(chip);
          });
          gScan.appendChild(lbar);
        }

        if (disc.models_discovered.length) {
          const harnessRank = new Map();
          disc.harnesses.forEach(([h], idx) => harnessRank.set(h, idx));
          const inferHarnessForModel = (m) => {
            if (Array.isArray(m.harnesses) && m.harnesses.length) return m.harnesses[0];
            const nm = String(m.model_name || '').toLowerCase();
            if (nm.includes('gemini') || nm.includes('neon') || nm.includes('helium') || nm.includes('carbon')) return 'antigravity';
            if (nm.includes('claude') || nm.includes('opus') || nm.includes('sonnet') || nm.includes('fable') || nm.includes('haiku')) return 'claude_code';
            if (nm.includes('gpt') || nm.includes('codex') || nm.includes('o1') || nm.includes('o3') || nm.includes('o4')) return 'codex';
            if (nm.includes('grok')) return 'grok';
            if (nm.includes('deepseek') && nm.startsWith('~')) return 'hermes';
            if (nm.includes('/')) return 'opencode';
            return 'other';
          };

          const mlist = el('div', 'model-map-list');
          const shownModels = s.showAllModels ? disc.models_discovered : disc.models_discovered.slice(0, 24);
          const groupsMap = new Map();
          shownModels.forEach((m) => {
            const hKey = inferHarnessForModel(m);
            if (!groupsMap.has(hKey)) groupsMap.set(hKey, []);
            groupsMap.get(hKey).push(m);
          });
          const sortedGroups = [...groupsMap.entries()].sort((a, b) => {
            const ra = harnessRank.has(a[0]) ? harnessRank.get(a[0]) : 999;
            const rb = harnessRank.has(b[0]) ? harnessRank.get(b[0]) : 999;
            if (ra !== rb) return ra - rb;
            const ta = a[1].reduce((acc, x) => acc + (x.turns || 0), 0);
            const tb = b[1].reduce((acc, x) => acc + (x.turns || 0), 0);
            return tb - ta;
          });

          sortedGroups.forEach(([hKey, models]) => {
            models.sort((a, b) => (b.turns || 0) - (a.turns || 0) || String(a.model_name).localeCompare(String(b.model_name)));
            const [hLabel, hIcon] = HARNESS_META[hKey] || [hKey === 'other' ? 'Other / Custom' : hKey.replace(/_/g, ' '), null];
            const grp = el('div', 'model-harness-group');
            const head = el('div', 'model-harness-head');
            const hLeft = el('div', 'model-harness-head-left');
            if (hIcon) hLeft.appendChild(makeHarnessBadge(hIcon, 15));
            hLeft.appendChild(el('span', 'model-harness-title', hLabel));
            const grpTurns = models.reduce((acc, x) => acc + (x.turns || 0), 0);
            head.append(hLeft, el('span', 'mono-dim', `${models.length} ${models.length === 1 ? 'model' : 'models'} · ${fmtNum(grpTurns)} turns`));
            grp.appendChild(head);

            models.forEach((m) => {
              const linColor = colorFor(m.resolved_lineage);
              const row = el('div', 'model-map-row' + (m.is_fallback ? ' fallback' : ''));
              row.style.borderLeft = `3px solid ${m.is_fallback ? 'var(--orange)' : linColor}`;

              const left = el('div', 'model-map-left');
              const subLine = el('div', 'lbar-ident');
              subLine.appendChild(el('span', 'mono-dim', `${fmtNum(m.turns)} turns · ${m.sessions} sessions`));
              const extraHarnesses = Array.isArray(m.harnesses) ? m.harnesses.slice(1) : [];
              extraHarnesses.forEach((eh) => {
                const [eLabel] = HARNESS_META[eh] || [eh.replace(/_/g, ' '), null];
                subLine.appendChild(el('span', 'model-also-tag', `+ ${eLabel}`));
              });
              left.append(
                el('span', 'mono-strong', m.model_name || '(unknown model)'),
                subLine
              );

              const right = el('div', 'model-map-right');
              const linTarget = el('span', 'lineage-target');
              const linName = el('span', 'mono-strong', (m.resolved_lineage || 'default').toUpperCase());
              linName.style.color = linColor;
              linTarget.append(makeAgentAvatar(m.resolved_lineage, { size: 22 }), linName);
              right.append(el('span', 'mono-dim', '→'), linTarget);
              if (m.is_fallback) right.appendChild(el('span', 'embed-tag warn', 'UNMAPPED'));

              const isEditing = s.remapModel === m.model_name;
              if (m.model_name) {
                const btnToggle = el('button', 'mini-btn remap-btn' + (m.is_fallback ? ' accent' : ''), isEditing ? 'CANCEL' : (m.is_fallback ? 'ASSIGN' : 'REMAP'));
                btnToggle.type = 'button';
                btnToggle.disabled = Boolean(s.busy);
                btnToggle.addEventListener('click', () => {
                  s.remapModel = isEditing ? null : m.model_name;
                  renderSetupWizard();
                });
                right.appendChild(btnToggle);
              }
              row.append(left, right);

              if (isEditing && m.model_name) {
                const editor = el('div', 'model-remap-bar');
                const existingOpts = wizardLineageOptions(m.resolved_lineage);
                let picked = m.resolved_lineage || (!isFreshPreview && state.configOriginal && state.configOriginal.default_agent_id) || 'default';
                const sel = makeSelect(existingOpts, picked, (v) => { picked = v; customInp.value = ''; }, { searchable: true });
                const customInp = el('input', 'tact-input map-mini-inp');
                customInp.placeholder = 'or type new lineage name…';
                const btnSave = el('button', 'mini-btn accent remap-save-btn', 'SAVE');
                btnSave.type = 'button';
                btnSave.disabled = Boolean(s.busy);
                const commit = () => {
                  const tgt = (customInp.value.trim() || picked || '').trim();
                  if (!tgt) return;
                  s.remapModel = null;
                  quickMapModelAlias(m.model_name, tgt);
                };
                btnSave.addEventListener('click', commit);
                customInp.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); commit(); } });
                editor.append(el('span', 'meta-k', 'ASSIGN TO'), sel, customInp, btnSave);
                row.appendChild(editor);
              }

              grp.appendChild(row);
            });
            mlist.appendChild(grp);
          });
          gScan.appendChild(mlist);
          if (disc.models_discovered.length > 24) {
            const btnMore = el('button', 'mini-btn', s.showAllModels
              ? 'SHOW TOP 24 MODELS'
              : `SHOW ALL ${disc.models_discovered.length} DISCOVERED MODELS`);
            btnMore.type = 'button';
            btnMore.addEventListener('click', () => {
              s.showAllModels = !s.showAllModels;
              renderSetupWizard();
            });
            gScan.appendChild(btnMore);
          }
        }
      } else {
        gScan.appendChild(el('div', 'mono-dim', 'Scanning installed harnesses for historical transcripts…'));
      }

      const gRun = el('div', 'cfg-group');
      gRun.appendChild(makeGroupTitle('BACKPROPAGATION OPTIONS'));
      gRun.appendChild(makeRow(
        'Lineage Mode',
        'Separate memory per AI model lineage, or merge all chats into one identity.',
        makeSelect(
          [
            { value: 'multi-lineage', label: 'MULTI-LINEAGE', sub: 'Recommended · separate per model', color: token('cyan') },
            { value: 'single', label: 'SINGLE AGENT', sub: 'Merges all models together', color: token('orange') },
          ],
          s.backfillMode,
          (v) => {
            s.backfillMode = v;
            s.confirmSingleAgent = false;
            if (v !== 'single') s.backfillTarget = '';
            renderSetupWizard();
          },
          { searchable: false }
        )
      ));
      if (s.backfillMode === 'single') {
        const warn = el('div', 'single-agent-warn');
        warn.append(
          el('div', 'mono-strong', 'NOT RECOMMENDED — SINGLE-AGENT MERGE'),
          el('div', 'cfg-desc', 'Multi-lineage continuity is the core reason Kiroku exists. Merging all models into one identity erases voice isolation, per-agent self_core, and sibling awareness.')
        );
        gRun.appendChild(warn);
      }
      const targetOpts = [{ value: '', label: 'ALL DISCOVERED LINEAGES' }, ...wizardLineageOptions('')];
      gRun.appendChild(makeRow(
        'Generate Catch-Up Prompts For',
        'Leave on ALL DISCOVERED LINEAGES to generate a catch-up prompt for every AI, or pick one lineage to run first.',
        makeSelect(targetOpts, s.backfillTarget, (v) => { s.backfillTarget = v; }, { searchable: true })
      ));
      gRun.appendChild(makeRow(
        'Wait for Vector Embeddings',
        'Off (default): finishes in seconds while the daemon embeds in the background. Turn on to block until every vector finishes.',
        makeToggle(s.backfillEmbed, (v) => { s.backfillEmbed = v; })
      ));

      if (s.confirmSingleAgent && s.backfillMode === 'single') {
        const cbox = el('div', 'single-agent-confirm');
        cbox.append(
          el('div', 'mono-strong', 'CONFIRM SINGLE-AGENT MODE (NOT RECOMMENDED)'),
          el('div', 'cfg-desc', 'Multi-lineage autobiographical memory is THE core reason Kiroku exists — giving every model lineage its own voice-isolated self_core, first-person episodes, and sibling continuity instead of collapsing distinct minds into one flat identity. Are you sure you want to merge every discovered model into a single agent?')
        );
        const crow = el('div', 'reader-actions');
        const btnKeep = el('button', 'mini-btn accent', 'USE MULTI-LINEAGE (RECOMMENDED)');
        btnKeep.type = 'button';
        btnKeep.addEventListener('click', () => {
          s.backfillMode = 'multi-lineage';
          s.confirmSingleAgent = false;
          renderSetupWizard();
        });
        const btnProceed = el('button', 'mini-btn danger', 'MERGE INTO ONE AGENT ANYWAY');
        btnProceed.type = 'button';
        btnProceed.disabled = Boolean(s.busy);
        btnProceed.addEventListener('click', () => runBackfillExtract({ confirmedSingle: true }));
        crow.append(btnKeep, btnProceed);
        cbox.appendChild(crow);
        gRun.appendChild(cbox);
      }

      body.append(gScan, gRun);

      const freshRun = Boolean(s.backfillResult && s.backfillResult.prompts);
      const prompts = freshRun ? s.backfillResult.prompts : (isFreshPreview ? [] : (st.existing_prompts || []));
      if (prompts.length) {
        const gPrompts = el('div', 'cfg-group');
        gPrompts.appendChild(makeGroupTitle(`LINEAGE CATCH-UP PROMPTS (${prompts.length})`));
        gPrompts.appendChild(el('div', 'cfg-desc', freshRun
          ? 'Paste a lineage’s prompt into a chat with that AI (e.g. paste OPUS’s prompt into Claude) so it reads its imported past chats and writes its own memories.'
          : 'Paste a lineage’s prompt into a chat with that AI so it can read its imported past chats and write its own memories. Click INDEX & GENERATE PROMPTS below to refresh these anytime.'));
        const plist = el('div', 'prompt-list');
        prompts.forEach((p) => {
          const card = el('div', 'prompt-card');
          card.style.borderLeft = `3px solid ${colorFor(p.lineage)}`;
          const top = el('div', 'prompt-card-head');
          const idWrap = el('div', 'lbar-ident');
          const name = el('span', 'mono-strong', p.lineage.toUpperCase());
          name.style.color = colorFor(p.lineage);
          idWrap.append(makeAgentAvatar(p.lineage, { size: 22 }), name);
          if (p.turns) idWrap.appendChild(el('span', 'mono-dim', `${fmtNum(p.turns)} turns`));
          const acts = el('div', 'reader-actions');
          const expanded = s.expandedPrompt === p.lineage;
          const btnView = el('button', 'mini-btn', expanded ? 'HIDE' : 'PREVIEW');
          btnView.type = 'button';
          btnView.addEventListener('click', () => {
            s.expandedPrompt = expanded ? null : p.lineage;
            renderSetupWizard();
          });
          const btnCopy = el('button', 'mini-btn accent', 'COPY PROMPT');
          btnCopy.type = 'button';
          btnCopy.addEventListener('click', () => copyText(p.prompt_text, `${p.lineage.toUpperCase()} BACKFILL PROMPT`));
          acts.append(btnView, btnCopy);
          top.append(idWrap, acts);
          card.appendChild(top);
          if (expanded) {
            card.appendChild(el('pre', 'prompt-preview', p.prompt_text));
          }
          plist.appendChild(card);
        });
        gPrompts.appendChild(plist);
        body.appendChild(gPrompts);
      }

      const btnBack = el('button', 'mini-btn', '← HARNESSES');
      btnBack.type = 'button';
      btnBack.addEventListener('click', () => { s.step = 'harnesses'; renderSetupWizard(); });
      const btnExec = el('button', 'mini-btn accent', 'INDEX & GENERATE PROMPTS');
      btnExec.type = 'button';
      btnExec.disabled = Boolean(s.busy) || !st.kiroku_bin;
      btnExec.addEventListener('click', () => runBackfillExtract());
      const btnNext = el('button', 'inv-btn', 'NEXT: FALLBACK & FINISH →');
      btnNext.type = 'button';
      btnNext.addEventListener('click', () => { s.step = 'finish'; renderSetupWizard(); });
      footActions.append(btnBack, btnExec, btnNext);
    } else if (s.step === 'finish') {
      const isFreshPreview = isFreshPreviewMode();
      const cfg = isFreshPreview ? null : state.configOriginal;
      const d = s.initDraft || { agent_id: (cfg && cfg.default_agent_id) || 'default' };
      s.initDraft = d;
      const discAgents = ((s.discover && s.discover.by_agent) || []).map(([ag]) => ag);
      const baseOpts = wizardLineageOptions(d.agent_id);
      const seenVals = new Set(baseOpts.map((o) => o.value.toLowerCase()));
      discAgents.forEach((ag) => {
        if (!ag || NON_AGENTS.has(ag.toLowerCase()) || seenVals.has(ag.toLowerCase())) return;
        seenVals.add(ag.toLowerCase());
        baseOpts.push({ value: ag, label: ag.toUpperCase(), sub: 'DISCOVERED', agentId: ag });
      });
      const currentVal = d.agent_id || (cfg && cfg.default_agent_id) || 'default';
      if (!seenVals.has(currentVal.toLowerCase())) {
        baseOpts.push({ value: currentVal, label: currentVal.toUpperCase(), sub: 'FALLBACK' });
      }

      const g = el('div', 'cfg-group');
      g.appendChild(makeGroupTitle('FALLBACK LINEAGE (`defaults.agent_id`)'));
      g.appendChild(makeRow(
        '',
        'Used when a tool call or harness does not specify KIROKU_AGENT_ID.',
        makeSelect(baseOpts, currentVal, (v) => { d.agent_id = v; renderSetupWizard(); }, { searchable: true })
      ));
      const changed = isFreshPreview
        ? Boolean(d.agent_id && d.agent_id !== 'default')
        : Boolean(cfg && cfg.default_agent_id !== d.agent_id);
      body.appendChild(g);

      // Per-harness default identity assignments (clamped to each harness's available lineages!)
      const detectedHarnesses = wizardHarnesses()
        .filter((h) => h.detected && h.kind !== 'orchestrator' && h.slug !== 'hermes');
      if (detectedHarnesses.length) {
        s.finishHarnessAgents = s.finishHarnessAgents || {};
        const gH = el('div', 'cfg-group');
        gH.appendChild(makeGroupTitle('PER-HARNESS DEFAULT IDENTITIES'));
        gH.appendChild(el('div', 'cfg-desc',
          'Each AI harness can default to its own primary lineage (clamped to models available in that harness).'));
        const hList = el('div', 'finish-harness-list');
        detectedHarnesses.forEach((h) => {
          const rawProbed = Array.isArray(h.available_lineages) ? h.available_lineages : [];
          const onlyDefaultUnwired = !h.mcp_wired
            && rawProbed.length === 1
            && String(rawProbed[0] || '').trim().toLowerCase() === 'default';
          const opts = [];
          const seenH = new Set();
          if (!onlyDefaultUnwired) {
            rawProbed.forEach((raw) => {
              const k = String(raw || '').trim().toLowerCase();
              if (!k || seenH.has(k)) return;
              seenH.add(k);
              const disp = isFreshPreview
                ? (KNOWN_LINEAGE_NAMES[k] || k.replace(/[-_]+/g, ' ').replace(/\b[a-z]/g, (c) => c.toUpperCase()))
                : lineageNameFor(k);
              const mod = isFreshPreview ? '' : mappedModelFor(k, h.slug);
              const sub = mod && mod.toLowerCase() !== k ? `${k} · ${mod}` : (disp.toLowerCase() === k ? '' : k);
              opts.push({ value: k, label: disp, sub, color: colorFor(k), agentId: k });
            });
          }
          const unconfigured = !opts.length;
          if (unconfigured) {
            opts.push({ value: '', label: 'NOT CONFIGURED', sub: 'No models detected' });
          }
          const wiredCur = (h.wired_agent_id || '').toLowerCase();
          const curSel = unconfigured
            ? ''
            : (s.finishHarnessAgents[h.slug] && seenH.has(s.finishHarnessAgents[h.slug])
              ? s.finishHarnessAgents[h.slug]
              : (wiredCur && seenH.has(wiredCur) ? wiredCur : (opts[0] ? opts[0].value : '')));
          if (!unconfigured) s.finishHarnessAgents[h.slug] = curSel;

          const row = el('div', 'finish-harness-row');
          const idWrap = el('div', 'lbar-ident');
          idWrap.append(
            makeHarnessBadge(h.slug, 20),
            el('span', 'mono-strong', h.name),
            el('span', 'mono-dim', h.mcp_wired ? 'wired' : 'unwired')
          );
          const sel = makeSelect(
            opts,
            curSel,
            (v) => { s.finishHarnessAgents[h.slug] = v; renderSetupWizard(); },
            { searchable: opts.length > 8, disabled: unconfigured || opts.length <= 1 }
          );
          const canApply = APPLY_HARNESSES.has(h.slug) && !unconfigured && Boolean(st.kiroku_bin);
          const alreadySynced = h.mcp_wired && Boolean(wiredCur) && curSel === wiredCur;
          const btnLabel = unconfigured
            ? 'UNAVAILABLE'
            : alreadySynced
              ? 'WIRED ✓'
              : canApply
                ? 'APPLY'
                : 'COPY CFG';
          const btnAct = el('button', 'mini-btn' + (canApply && !alreadySynced ? ' accent' : ''), btnLabel);
          btnAct.type = 'button';
          btnAct.disabled = Boolean(s.busy) || unconfigured || alreadySynced;
          if (unconfigured) btnAct.title = 'No models configured or observed for this harness yet';
          else if (alreadySynced) btnAct.title = `${h.name} is already wired with ${curSel.toUpperCase()}`;
          btnAct.addEventListener('click', async () => {
            if (isFreshPreview) {
              if (canApply) {
                h.mcp_wired = true;
                h.wired_agent_id = curSel;
                delete s.finishHarnessAgents[h.slug];
                showToast(`Preview mode: ${h.name} default set to ${curSel.toUpperCase()}`);
                renderSetupWizard();
              } else {
                const prevAg = state.wizardAgent;
                state.wizardAgent = curSel || currentVal;
                const snip = buildHarnessPreview(h).config;
                state.wizardAgent = prevAg;
                copyText(snip, `${h.name} CONFIG`);
              }
              return;
            }
            if (canApply) {
              s.busy = `Applying ${curSel.toUpperCase()} default to ${h.name}…`;
              renderSetupWizard();
              try {
                const bud = (h.agent_budgets && h.agent_budgets[curSel]) || h.wired_brief_budget || h.default_brief_budget || 8192;
                await invoke('apply_harness_mcp', { harness: h.slug, agentId: curSel, budget: bud });
                delete s.finishHarnessAgents[h.slug];
                const stNext = await invoke('get_setup_status').catch(() => null);
                if (stNext) state.setup.status = stNext;
                await refreshAll();
                showToast(`${h.name} default set to ${curSel.toUpperCase()}`);
              } catch (err) {
                reportFault('HARNESS APPLY FAILED')(err);
              } finally {
                s.busy = null;
                renderSetupWizard();
              }
            } else {
              const prevAg = state.wizardAgent;
              state.wizardAgent = curSel || currentVal;
              const snip = buildHarnessPreview(h).config;
              state.wizardAgent = prevAg;
              copyText(snip, `${h.name} CONFIG`);
            }
          });
          row.append(idWrap, sel, btnAct);
          hList.appendChild(row);
        });
        gH.appendChild(hList);
        body.appendChild(gH);
      }

      const btnBack = el('button', 'mini-btn', '← BACKFILL');
      btnBack.type = 'button';
      btnBack.addEventListener('click', () => { s.step = 'backfill'; renderSetupWizard(); });
      const btnDone = el('button', 'inv-btn', changed ? 'SAVE FALLBACK & FINISH' : 'FINISH');
      btnDone.type = 'button';
      btnDone.disabled = Boolean(s.busy);
      btnDone.addEventListener('click', async () => {
        if (isFreshPreview) {
          showToast(changed
            ? `Preview mode: fallback lineage set to ${d.agent_id.toUpperCase()}`
            : 'Preview mode: setup complete');
          closeSetupWizard();
          return;
        }
        if (!changed || !state.configOriginal) {
          closeSetupWizard();
          return;
        }
        s.busy = `Saving fallback lineage (${d.agent_id}) & reloading daemon…`;
        renderSetupWizard();
        try {
          const res = await invoke('save_config_patch', {
            req: {
              expected_sha256: state.configOriginal.config_sha256 || '',
              changes: [{ section: 'defaults', key: 'agent_id', value: d.agent_id }],
              sleep_agents: null,
              reload_daemon: true,
            },
          });
          await refreshAll();
          showToast(`Fallback lineage set to ${d.agent_id.toUpperCase()}${res.daemon_reloaded ? ' · Daemon reloaded' : ''}`);
          closeSetupWizard();
        } catch (err) {
          reportFault('FALLBACK SAVE FAILED')(err);
        } finally {
          s.busy = null;
          if (setupOpen()) renderSetupWizard();
        }
      });
      footActions.append(btnBack, btnDone);
    }
  }

  // ---- VIEW 4: DREAMING (SLEEP CONSOLIDATION, AGENT PERMISSIONS & RESEARCH RIGOR) ----
  // Header badges only; rows and controls keep their DOM (and keyboard focus) across edits.
  function syncDreamHeader() {
    const d = state.configDraft;
    if (!d) return;
    $('dream-sleep-badge').textContent = d.sleep_enabled ? 'ACTIVE' : 'PAUSED';
    const rigorModeEl = $('dream-rigor-mode');
    if (rigorModeEl) rigorModeEl.textContent = '';
  }

  const STOCK_CATEGORIES = ['engineering', 'research', 'group_event', 'self_model', 'relational', 'creative'];
  const uniqueValues = (list) => [...new Map(list.filter(Boolean).map((v) => [v.toLowerCase(), v])).values()];

  function categorySuggestions() {
    const known = (state.overview && state.overview.known_categories) || [];
    return uniqueValues([...STOCK_CATEGORIES, ...known]);
  }

  function projectSuggestions() {
    const known = (state.overview && state.overview.known_projects) || [];
    return uniqueValues(known);
  }

  // ---- SLEEP AGENTS: ADD / REMOVE ----
  // The harness values `[[sleep.agents]]` accepts (rust/src/config.rs).
  const SLEEP_HARNESSES = ['agy', 'claude', 'codex', 'opencode', 'grok', 'hermes', 'omp', 'pi', 'cursor'];
  const NON_AGENTS = new Set(['group', 'user', 'raw_index', 'default', '']);
  const sameAgent = (a, b) => (a || '').toLowerCase() === (b || '').toLowerCase();

  function addSleepAgent(agentId, harness) {
    const id = agentId.trim().toLowerCase();
    const ident = agentIdentityFor(id);
    // Undoing a staged removal restores the entry exactly, so it leaves no diff behind
    const original = (state.configOriginal.sleep_agents || []).find((sa) => sameAgent(sa.agent_id, id));
    state.configDraft.sleep_agents.push(original && (!harness || harness === original.harness)
      ? JSON.parse(JSON.stringify(original))
      : {
        agent_id: id,
        harness,
        model: 'default',
        profile: harness === 'hermes' ? (ident && ident.profile) || null : null,
        tool_policy: 'kiroku_only',
        allow_web: false,
        allow_unrestricted_tools: false,
        single_pass: false,
        dream_on_idle: false,
        workdir: null,
        agenda: null,
        timeout_secs: null,
        timeout_mode: null,
        pass2_timeout_secs: null,
        pass2_timeout_mode: null,
      });
    state.agentPickerOpen = false;
    renderDreaming();
    const card = [...document.querySelectorAll('.dream-agent-card')].find((n) => n.dataset.agent === id);
    if (card) flashNode(card);
  }

  function removeSleepAgent(sa) {
    const list = state.configDraft.sleep_agents;
    list.splice(list.indexOf(sa), 1);
    renderDreaming();
    $('btn-add-agent').focus({ preventScroll: true });
  }

  function makeAgentPicker() {
    const listed = new Set(state.configDraft.sleep_agents.map((sa) => (sa.agent_id || '').toLowerCase()));
    const lineages = ((state.overview && state.overview.lineages) || []).map((l) => l.agent_id);
    const found = uniqueValues([...lineages, ...Object.keys(state.agentIdentities)])
      .map((id) => id.toLowerCase())
      .filter((id) => !listed.has(id) && !NON_AGENTS.has(id));

    const panel = el('div', 'agent-picker');
    const list = el('div', 'agent-picker-list');
    const customId = el('input', 'tact-input');
    let harness = '';
    const addBtn = el('button', 'mini-btn', 'ADD');
    const harnessHost = el('div', 'agent-picker-harness');
    const harnessSelect = () => {
      clear(harnessHost);
      harnessHost.appendChild(labelControl(makeSelect(
        [{ value: '', label: 'HARNESS…' }, ...SLEEP_HARNESSES.map((h) => ({ value: h, label: h }))],
        harness,
        (v) => { harness = v; sync(); },
        { searchable: false }
      ), 'Harness for the new agent'));
    };
    const idOk = () => /^[a-z0-9][a-z0-9_.-]*$/i.test(customId.value.trim());
    function sync() {
      const id = customId.value.trim().toLowerCase();
      const dup = listed.has(id);
      addBtn.disabled = !idOk() || dup || NON_AGENTS.has(id) || !harness;
      addBtn.title = dup ? `${id} is already listed` : !id ? 'Enter an agent id' : !idOk() || NON_AGENTS.has(id) ? 'Not a usable agent id' : !harness ? 'Pick a harness' : '';
    }

    const renderList = (q) => {
      clear(list);
      const rows = found.filter((id) => {
        const ident = agentIdentityFor(id);
        return matchesWords(searchable(`${id} ${(ident && ident.display_name) || ''} ${(ident && ident.harness) || ''}`), q);
      });
      rows.forEach((id) => {
        const ident = agentIdentityFor(id);
        const detected = ((ident && ident.harness) || '').toLowerCase();
        const usable = SLEEP_HARNESSES.includes(detected);
        const row = el('button', 'agent-picker-row');
        row.type = 'button';
        const disp = displayNameFor(id);
        const name = el('span', 'mono-strong', disp.toUpperCase());
        name.style.color = colorFor(id);
        const label = el('span', 'lbar-ident');
        label.append(makeAgentAvatar(id, { size: 22 }), name);
        if (!sameAgent(disp, id)) label.appendChild(el('span', 'mono-dim', id));
        row.append(label, el('span', 'mono-dim', usable ? detected : 'pick harness'));
        row.addEventListener('click', (e) => {
          e.stopPropagation();
          if (usable) { addSleepAgent(id, detected); return; }
          customId.value = id;
          sync();
          harnessHost.querySelector('.cselect-trigger').focus();
        });
        list.appendChild(row);
      });
      if (!rows.length) list.appendChild(el('div', 'cselect-none', found.length ? 'No match.' : 'Every known agent is already listed.'));
    };

    if (found.length > SELECT_FILTER_MIN) {
      const filter = el('input', 'cselect-filter');
      filter.type = 'text';
      filter.placeholder = `Filter ${found.length} agents…`;
      filter.autocomplete = 'off';
      filter.spellcheck = false;
      filter.setAttribute('aria-label', 'Filter agents');
      filter.addEventListener('input', () => renderList(filter.value.trim()));
      panel.appendChild(filter);
    }

    const foot = el('div', 'agent-picker-foot');
    customId.type = 'text';
    customId.placeholder = 'Custom agent id';
    customId.autocomplete = 'off';
    customId.spellcheck = false;
    customId.setAttribute('aria-label', 'Custom agent id');
    addBtn.type = 'button';
    const submit = () => { if (!addBtn.disabled) addSleepAgent(customId.value, harness); };
    addBtn.addEventListener('click', submit);
    customId.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); submit(); } });
    customId.addEventListener('input', () => {
      const known = agentIdentityFor(customId.value.trim());
      const detected = ((known && known.harness) || '').toLowerCase();
      if (SLEEP_HARNESSES.includes(detected) && detected !== harness) { harness = detected; harnessSelect(); }
      sync();
    });
    foot.append(customId, harnessHost, addBtn);

    panel.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || activeDropdownCloser) return;
      e.stopPropagation();
      state.agentPickerOpen = false;
      renderDreaming();
      $('btn-add-agent').focus({ preventScroll: true });
    });

    harnessSelect();
    sync();
    renderList('');
    panel.append(list, foot);
    return panel;
  }

  // Scroll to a node and mark it long enough to be found.
  function flashNode(node) {
    node.scrollIntoView({ block: 'center' });
    node.classList.add('flash');
    setTimeout(() => node.classList.remove('flash'), 1800);
  }

  function computeDreamRigorSig() {
    return JSON.stringify({
      r: state.rigorSnap || null,
      sl: state.sleepState || null,
      sha: state.configOriginal && state.configOriginal.config_sha256,
      ps: state.ops && state.ops.pending_sessions_hint,
      ue: state.ops && state.ops.unconsolidated_episodes_hint,
    });
  }

  function sanitizeSandboxSegment(agentId) {
    const clean = String(agentId || '')
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, '-')
      .replace(/^-+|-+$/g, '');
    return clean || 'default';
  }

  function resolveDreamWorkdirPlaceholder(draft, agentId) {
    const rawRoot = (draft && draft.sleep_sandbox_dir ? String(draft.sleep_sandbox_dir).trim() : '')
      || (draft && draft.default_sleep_sandbox_display)
      || '~/.local/share/kiroku/.sleep_sandbox';
    const root = rawRoot.replace(/[\\/]+$/, '');
    const sep = root.includes('\\') && !root.includes('/') ? '\\' : '/';
    return draft && draft.sleep_shared_workspace
      ? `${root}${sep}shared`
      : `${root}${sep}${sanitizeSandboxSegment(agentId)}`;
  }

  function effectiveSleepPermissions(sa) {
    const h = String((sa && sa.harness) || '').trim().toLowerCase();
    const mechScoped = ['claude', 'hermes', 'hermes-agent', 'grok', 'opencode', 'pi', 'agy', 'antigravity'].includes(h);
    const mechReadOnly = ['claude', 'hermes', 'hermes-agent', 'codex'].includes(h);
    const webWired = ['claude', 'hermes', 'hermes-agent'].includes(h);
    const legacyAuto = (!sa.tool_policy || sa.tool_policy === '') && Boolean(sa.allow_unrestricted_tools)
      && ['claude', 'hermes', 'hermes-agent'].includes(h);
    const policy = legacyAuto ? 'autonomous' : (sa.tool_policy || 'kiroku_only');

    const dreamIdle = policy === 'kiroku_only'
      ? { on: false, locked: true, title: 'Requires SCOPED / CUSTOM or FULLY AUTONOMOUS' }
      : { on: Boolean(sa.dream_on_idle), locked: false, title: 'Run Pass 2 dream-time even when idle' };

    let allowWeb;
    if (policy === 'autonomous') {
      allowWeb = { on: true, locked: true, title: 'Forced ON by FULLY AUTONOMOUS' };
    } else if (policy === 'read_only') {
      allowWeb = webWired
        ? { on: Boolean(sa.allow_web), locked: false, title: 'Read-only web lookup during Pass 2' }
        : { on: false, locked: true, title: 'Web scoping supported on Claude & Hermes only' };
    } else {
      allowWeb = { on: false, locked: true, title: 'Disabled in REFLECTION ONLY' };
    }

    let unscoped;
    if (policy === 'autonomous') {
      unscoped = { on: true, locked: true, needsWaiver: false, title: 'Forced ON by FULLY AUTONOMOUS' };
    } else if (policy === 'read_only') {
      unscoped = mechReadOnly
        ? { on: false, locked: true, needsWaiver: false, title: `${h || 'Harness'} enforces read-only natively` }
        : {
          on: Boolean(sa.allow_unrestricted_tools),
          locked: false,
          needsWaiver: !sa.allow_unrestricted_tools,
          title: `${h || 'Harness'} lacks native read-only scoping — enable waiver or use Claude/Hermes/Codex`,
        };
    } else {
      unscoped = mechScoped
        ? { on: false, locked: true, needsWaiver: false, title: `${h || 'Harness'} enforces reflection-only natively` }
        : {
          on: Boolean(sa.allow_unrestricted_tools),
          locked: false,
          needsWaiver: !sa.allow_unrestricted_tools,
          title: `${h || 'Harness'} lacks native MCP-only scoping — enable waiver or use a scoped harness`,
        };
    }

    let singlePass;
    if (policy === 'kiroku_only') {
      singlePass = { on: true, locked: true, title: 'Forced ON in REFLECTION ONLY' };
    } else if (!mechScoped) {
      singlePass = { on: true, locked: true, title: `Forced ON · ${h || 'harness'} lacks scoped Pass 1 sandbox` };
    } else {
      singlePass = { on: Boolean(sa.single_pass), locked: false, title: 'Run consolidation and dream-time in one pass' };
    }

    const pass2Locked = policy === 'kiroku_only';
    return { policy, dreamIdle, allowWeb, unscoped, singlePass, pass2Locked, needsWaiver: Boolean(unscoped.needsWaiver) };
  }

  function latestSleepRunFor(agentId) {
    const st = state.sleepState;
    if (!st || !st.exists || !Array.isArray(st.results)) return null;
    for (let i = st.results.length - 1; i >= 0; i -= 1) {
      if (sameAgent(st.results[i].agent_id, agentId)) return st.results[i];
    }
    return null;
  }

  function formatSleepRelTime(iso) {
    if (!iso) return '';
    const t = Date.parse(iso);
    if (!Number.isFinite(t)) return '';
    const diff = Math.max(0, Math.round((Date.now() - t) / 1000));
    if (diff < 60) return 'just now';
    if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
    if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
    return `${Math.floor(diff / 86400)}d ago`;
  }

  async function openAgentLastDream(agentId, btn) {
    if (btn) btn.disabled = true;
    try {
      const rows = await invoke('list_episodes', {
        query: null,
        author: agentId,
        category: null,
        epistemicStatus: null,
        dreamOnly: true,
        limit: 1,
        offset: 0,
      });
      if (!rows || !rows.length) {
        showToast(`No dream or sleep consolidation episodes recorded for ${String(agentId).toUpperCase()} yet.`);
        return;
      }
      const ep = rows[0];
      state.selectedAuthor = agentId;
      state.selectedEpistemicStatus = 'all';
      mountStatusFilterSelect();
      switchView('chronicle');
      state.feedMode = 'dreams';
      [['subtab-episodes', 'episodes'], ['subtab-dreams', 'dreams'], ['subtab-chapters', 'chapters'], ['subtab-raw', 'raw']].forEach(([id, m]) => {
        $(id).classList.toggle('active', m === 'dreams');
        $(id).setAttribute('aria-pressed', String(m === 'dreams'));
      });
      state.pinnedItem = { mode: 'dreams', item: ep };
      state.selectedDream = ep;
      if (state.overview && state.overview.lineages) {
        renderLineageBars(state.overview.lineages);
        renderHatchBar(state.overview.lineages);
      }
      await loadFeed();
      const row = [...$('episode-list').children].find((n) => n.dataset.id === ep.id);
      if (row) { row.scrollIntoView({ block: 'nearest' }); row.focus({ preventScroll: true }); }
    } catch (err) {
      reportFault('OPEN LAST DREAM FAILED')(err);
    } finally {
      if (btn) btn.disabled = false;
    }
  }

  async function openAgentAllDreams(agentId) {
    state.selectedAuthor = agentId;
    state.selectedEpistemicStatus = 'all';
    state.pinnedItem = null;
    mountStatusFilterSelect();
    switchView('chronicle');
    state.feedMode = 'dreams';
    [['subtab-episodes', 'episodes'], ['subtab-dreams', 'dreams'], ['subtab-chapters', 'chapters'], ['subtab-raw', 'raw']].forEach(([id, m]) => {
      $(id).classList.toggle('active', m === 'dreams');
      $(id).setAttribute('aria-pressed', String(m === 'dreams'));
    });
    if (state.overview && state.overview.lineages) {
      renderLineageBars(state.overview.lineages);
      renderHatchBar(state.overview.lineages);
    }
    $('episode-list').scrollTop = 0;
    await loadFeed();
  }

  function makeTimeoutModeSeg(mode, onChange, { disabled = false, label = 'Timeout mode' } = {}) {
    const cur = String(mode || 'soft').toLowerCase() === 'hard' ? 'hard' : 'soft';
    const wrap = el('div', 'mode-seg');
    wrap.setAttribute('role', 'group');
    wrap.setAttribute('aria-label', label);
    [
      ['soft', 'SOFT', 'Soft target · live MCP clock + grace'],
      ['hard', 'HARD', 'Hard cutoff · terminates at limit'],
    ].forEach(([val, text, tip]) => {
      const btn = el('button', 'mode-seg-btn' + (cur === val ? ` active ${val}` : ''), text);
      btn.type = 'button';
      btn.disabled = disabled;
      btn.title = tip;
      btn.setAttribute('aria-pressed', String(cur === val));
      btn.addEventListener('click', () => {
        if (disabled || cur === val) return;
        onChange(val);
      });
      wrap.appendChild(btn);
    });
    return wrap;
  }

  function hasCustomSleepLimits(sa) {
    return sa && (
      sa.timeout_secs != null
      || sa.timeout_mode != null
      || sa.pass2_timeout_secs != null
      || sa.pass2_timeout_mode != null
    );
  }

  function renderDreaming() {
    closeActiveDropdown();
    const d = state.configDraft;
    if (!d) return;
    const rig = state.rigorSnap;
    state._lastDreamRigorSig = computeDreamRigorSig();

    syncDreamHeader();
    syncSettingsNavBadges();

    // LEFT COLUMN: Sleep Consolidation Cadence + Per-Agent Tool Permissions
    const leftHost = $('dream-sleep-host');
    const keepScroll = [leftHost.scrollTop, $('dream-rigor-host').scrollTop];
    clear(leftHost);

    const gCadence = el('div', 'cfg-group');
    if (state.sleepConsole) {
      const sHost = el('div', 'ops-console sleep-console');
      renderOpsConsoleHost(sHost, state.sleepConsole, () => {
        state.sleepConsole = null;
        renderDreaming();
      });
      leftHost.appendChild(sHost);
    }
    gCadence.appendChild(makeGroupTitle('SLEEP CADENCE (`[sleep]`)'));
    gCadence.appendChild(makeRow(
      'Autonomous Sleep Enabled',
      'Two-pass first-person consolidation inside the shared daemon.',
      makeToggle(d.sleep_enabled, (v) => { d.sleep_enabled = v; })
    ));
    gCadence.appendChild(makeRow(
      'Cycle Interval (`sleep.interval_hours`)',
      'Hours between unattended sleep checks (min 1h).',
      makeStepper(d.sleep_interval_hours, { min: 1, max: 168, step: 1, unit: 'h' }, (v) => { d.sleep_interval_hours = v; })
    ));
    gCadence.appendChild(makeRow(
      'Session Idle Threshold (`sleep.idle_mins`)',
      'Minutes of silence before an active transcript is considered settled.',
      makeStepper(d.sleep_idle_mins, { min: 0, max: 240, step: 5, unit: 'm' }, (v) => { d.sleep_idle_mins = v; })
    ));
    const p1Mode = String(d.sleep_timeout_mode || 'soft').toLowerCase() === 'hard' ? 'hard' : 'soft';
    const p2Mode = String(d.sleep_pass2_timeout_mode || p1Mode).toLowerCase() === 'hard' ? 'hard' : 'soft';
    const p1Secs = Number(d.sleep_timeout_secs || 300);
    const p2Secs = Number(d.sleep_pass2_timeout_secs != null ? d.sleep_pass2_timeout_secs : p1Secs);

    const p1Ctrl = el('div', 'limit-ctrl-pair');
    p1Ctrl.append(
      makeTimeoutModeSeg(p1Mode, (nextMode) => {
        d.sleep_timeout_mode = nextMode;
        renderDreaming();
      }, { label: 'Pass 1 timeout mode' }),
      makeStepper(p1Secs, { min: 30, max: 86400, step: 30, unit: 's' }, (v) => {
        d.sleep_timeout_secs = v;
        renderSettingsDiff();
      })
    );
    gCadence.appendChild(makeRow(
      'Pass 1 Consolidation Limit (`sleep.timeout_secs`)',
      'Soft sends live MCP wrap-up cues; Hard cuts off the subprocess at the limit.',
      p1Ctrl
    ));

    const p2Ctrl = el('div', 'limit-ctrl-pair');
    p2Ctrl.append(
      makeTimeoutModeSeg(p2Mode, (nextMode) => {
        d.sleep_pass2_timeout_mode = nextMode;
        renderDreaming();
      }, { label: 'Pass 2 dream timeout mode' }),
      makeStepper(p2Secs, { min: 30, max: 86400, step: 30, unit: 's' }, (v) => {
        d.sleep_pass2_timeout_secs = v;
        renderSettingsDiff();
      })
    );
    gCadence.appendChild(makeRow(
      'Pass 2 Dream-Time Limit (`sleep.pass2_timeout_secs`)',
      'Separate budget for independent dream-time (`read_only` / `autonomous`). Defaults to Pass 1 if unset.',
      p2Ctrl
    ));

    const anySoft = p1Mode === 'soft' || p2Mode === 'soft'
      || (d.sleep_agents || []).some((sa) => sa.timeout_mode === 'soft' || sa.pass2_timeout_mode === 'soft');
    const graceVal = d.sleep_soft_grace_secs != null ? Number(d.sleep_soft_grace_secs) : 300;
    const graceStepper = makeStepper(graceVal, { min: 0, max: 7200, step: 30, unit: 's' }, (v) => {
      d.sleep_soft_grace_secs = v;
      renderSettingsDiff();
    });
    if (!anySoft) {
      graceStepper.querySelectorAll('button, input').forEach((n) => { n.disabled = true; });
    }
    const graceRow = makeRow(
      'Soft Wrap-Up Grace (`sleep.soft_grace_secs`)',
      'Extra window past soft limit before runaway kill (`0s` = no hard cutoff, stall-reap only if silent 5m).',
      graceStepper
    );
    if (!anySoft) {
      graceRow.classList.add('is-locked');
      graceRow.title = 'Inactive while Pass 1 and Pass 2 are HARD';
    }
    gCadence.appendChild(graceRow);

    const startupStallVal = d.sleep_startup_stall_secs != null ? Number(d.sleep_startup_stall_secs) : 300;
    gCadence.appendChild(makeRow(
      'Startup Stall Watchdog (`sleep.startup_stall_secs`)',
      'Reap early if 0 bytes logged and no Kiroku MCP activity during cold start (`0s` disables).',
      makeStepper(startupStallVal, { min: 0, max: 7200, step: 30, unit: 's' }, (v) => {
        d.sleep_startup_stall_secs = v;
        renderSettingsDiff();
      })
    ));

    const sandboxInp = el('input', 'tact-input');
    sandboxInp.type = 'text';
    sandboxInp.value = d.sleep_sandbox_dir || '';
    sandboxInp.placeholder = d.default_sleep_sandbox_display || '~/.local/share/kiroku/.sleep_sandbox';
    sandboxInp.autocomplete = 'off';
    sandboxInp.spellcheck = false;
    sandboxInp.setAttribute('aria-label', 'Root sleep sandbox directory');
    const syncAgentWorkdirPlaceholders = () => {
      document.querySelectorAll('.dream-workdir-input').forEach((inp) => {
        inp.placeholder = resolveDreamWorkdirPlaceholder(d, inp.dataset.agent || '');
      });
      document.querySelectorAll('.dream-shared-tag').forEach((tag) => {
        const agentId = tag.dataset.agent || '';
        const sa = (d.sleep_agents || []).find((x) => sameAgent(x.agent_id, agentId));
        tag.classList.toggle('hidden', !(d.sleep_shared_workspace && sa && !sa.workdir));
      });
    };
    sandboxInp.addEventListener('input', () => {
      d.sleep_sandbox_dir = sandboxInp.value.trim() || null;
      syncAgentWorkdirPlaceholders();
      renderSettingsDiff();
    });
    gCadence.appendChild(makeRow(
      'Root Sleep Sandbox (`sleep.sandbox_dir`)',
      'Parent folder for per-lineage `<root>/<agent>/` sandboxes and default Pass 2 workspaces.',
      sandboxInp
    ));
    gCadence.appendChild(makeRow(
      'Shared Dream Workspace (`sleep.shared_workspace`)',
      'Experimental: default Pass 2 to `<root>/shared` across lineages (serialized with `.workspace.lock`; Pass 1 stays isolated).',
      makeToggle(Boolean(d.sleep_shared_workspace), (v) => {
        d.sleep_shared_workspace = v;
        syncAgentWorkdirPlaceholders();
      })
    ));
    if (state.ops) {
      const qRow = el('div', 'hero-card-row');
      qRow.append(
        el('span', 'meta-k', 'LIVE REFLECTION QUEUE'),
        el('span', 'mono-bright', `${state.ops.pending_sessions_hint} settled sessions · ${state.ops.unconsolidated_episodes_hint} unconsolidated episodes`)
      );
      gCadence.appendChild(qRow);
    }

    const gAgents = el('div', 'cfg-group');
    const agentsHead = makeGroupTitle('AGENT PERMISSIONS (`[[sleep.agents]]`)');
    agentsHead.classList.add('with-action');
    const btnAdd = el('button', 'mini-btn', state.agentPickerOpen ? 'CLOSE' : '+ ADD AGENT');
    btnAdd.type = 'button';
    btnAdd.id = 'btn-add-agent';
    btnAdd.setAttribute('aria-expanded', String(!!state.agentPickerOpen));
    btnAdd.addEventListener('click', () => {
      state.agentPickerOpen = !state.agentPickerOpen;
      renderDreaming();
      const target = state.agentPickerOpen ? document.querySelector('.agent-picker input') : $('btn-add-agent');
      target.focus({ preventScroll: true });
    });
    agentsHead.appendChild(btnAdd);
    gAgents.appendChild(agentsHead);
    if (state.agentPickerOpen) gAgents.appendChild(makeAgentPicker());
    if (!d.sleep_agents.length) {
      gAgents.appendChild(el('div', 'mono-dim', 'No [[sleep.agents]] entries in config.toml. Unlisted lineages spend no quota.'));
    } else {
      d.sleep_agents.forEach((sa) => {
        const eff = effectiveSleepPermissions(sa);
        const card = el('div', 'dream-agent-card');
        card.dataset.agent = (sa.agent_id || '').toLowerCase();
        card.style.borderLeft = `4px solid ${colorFor(sa.agent_id)}`;

        const head = el('div', 'dream-agent-head');
        const idBox = el('div', 'dream-agent-id');
        idBox.appendChild(makeAgentAvatar(sa.agent_id, { size: 34, harness: sa.harness, cornerBadge: true }));
        const agDisp = displayNameFor(sa.agent_id);
        const agName = el('span', 'mono-strong', agDisp.toUpperCase());
        if (!sameAgent(agDisp, sa.agent_id)) agName.title = `${agDisp} (${sa.agent_id})`;
        agName.style.color = colorFor(sa.agent_id);
        const isHermes = ['hermes', 'hermes-agent'].includes((sa.harness || '').trim().toLowerCase());
        const runtime = el('span', 'mono-dim');
        const syncRuntime = () => {
          // With a named Hermes profile the profile picks the model, so "default" says nothing
          const model = isHermes && sa.profile && sa.model === 'default' ? '' : sa.model;
          const stray = !isHermes && sa.profile ? `profile ${sa.profile}` : ''; // only Hermes gets the editable field
          runtime.textContent = [sa.harness, model, stray].filter(Boolean).join(' · ');
        };
        syncRuntime();
        idBox.append(agName, runtime);

        const polSel = makeSelect(
          [
            {
              value: 'kiroku_only',
              label: 'REFLECTION ONLY',
              desc: 'Memory consolidation via Kiroku MCP only — no files, shell, or web',
              color: token('emerald'),
            },
            {
              value: 'read_only',
              label: 'SCOPED / CUSTOM',
              desc: 'Read-only workspace base with optional web, idle-dream & tool overrides',
              color: token('cyan'),
            },
            {
              value: 'autonomous',
              label: 'FULLY AUTONOMOUS',
              desc: 'Full tools in workdir — explore, prototype & leave morning notes',
              color: token('amber'),
            },
          ],
          eff.policy,
          (nextVal) => {
            sa.tool_policy = nextVal;
            renderDreaming();
          }
        );
        labelControl(polSel, `Tool policy for ${sa.agent_id}`);
        const btnRun = el('button', 'mini-btn', 'RUN');
        btnRun.type = 'button';
        btnRun.disabled = state.sleepBusy;
        btnRun.title = `Run ${sa.agent_id} now`;
        btnRun.addEventListener('click', () => runSleepNow(sa.agent_id, false));
        const btnRemove = el('button', 'mini-btn danger', 'REMOVE');
        btnRemove.type = 'button';
        btnRemove.setAttribute('aria-label', `Remove ${sa.agent_id} from sleep agents`);
        btnRemove.addEventListener('click', () => removeSleepAgent(sa));
        const headActions = el('div', 'dream-agent-actions');
        headActions.append(polSel, btnRun, btnRemove);
        head.append(idBox, headActions);

        // Live dream cycle telemetry + direct log / chronicle navigation
        const run = latestSleepRunFor(sa.agent_id);
        const statusStrip = el('div', 'dream-status-strip');
        const statusLeft = el('div', 'dream-status-left');
        const runPill = el('span', 'dream-run-pill');
        if (run) {
          const stCode = String(run.status || 'unknown').toLowerCase();
          const whenIso = run.finished_at || run.started_at || (state.sleepState && state.sleepState.last_run_at) || '';
          const rel = formatSleepRelTime(whenIso);
          const dur = Number.isFinite(run.duration_secs) ? fmtDurShort(run.duration_secs) : '';
          const overrun = Number.isFinite(run.soft_overrun_secs) && run.soft_overrun_secs > 0
            ? `(+${fmtDurShort(run.soft_overrun_secs)} grace)`
            : '';
          let tone = 'idle';
          let glyph = '○';
          let label = stCode.replace(/_/g, ' ').toUpperCase();
          if (stCode === 'ok') {
            tone = 'ok'; glyph = '✓'; label = 'OK';
          } else if (stCode === 'skipped_idle') {
            tone = 'idle'; glyph = '○'; label = 'IDLE';
          } else if (stCode === 'running') {
            tone = 'running'; glyph = '●'; label = 'RUNNING';
          } else if (stCode === 'would_run') {
            tone = 'idle'; glyph = '◎'; label = 'DRY RUN';
          } else if (stCode === 'auth_error') {
            tone = 'err'; glyph = '⚠'; label = 'AUTH ERROR';
          } else if (stCode === 'startup_stall') {
            tone = 'warn'; glyph = '⚡'; label = 'STARTUP STALL';
          } else if (stCode === 'stalled_timeout') {
            tone = 'err'; glyph = '⚠'; label = 'STALLED';
          } else if (stCode === 'blocked_unrestricted_harness' || stCode === 'workspace_busy') {
            tone = 'warn'; glyph = '⚠';
          } else {
            tone = 'err'; glyph = '⚠';
          }
          runPill.classList.add(tone);
          runPill.textContent = [ `${glyph} ${label}`, rel, dur, overrun ].filter(Boolean).join(' · ');
          const metaParts = [];
          if (whenIso) metaParts.push(`Last run: ${whenIso}`);
          if (run.execution_mode) metaParts.push(`Mode: ${run.execution_mode}`);
          if (run.pass1 && run.pass1.status) metaParts.push(`P1: ${run.pass1.status}`);
          if (run.pass2 && run.pass2.status) metaParts.push(`P2: ${run.pass2.status}`);
          if (Number.isFinite(run.pending_sessions)) metaParts.push(`Pending sessions: ${run.pending_sessions}`);
          if (run.exit_code != null) metaParts.push(`Exit code: ${run.exit_code}`);
          runPill.title = metaParts.join(' · ');
        } else if (state.sleepState && state.sleepState.status === 'running') {
          runPill.classList.add('running');
          runPill.textContent = '● CYCLE IN PROGRESS';
        } else {
          runPill.classList.add('idle');
          runPill.textContent = '○ NO RUN RECORDED';
        }
        statusLeft.appendChild(runPill);
        if (eff.needsWaiver) {
          const wPill = el('span', 'dream-waiver-pill', 'PAUSED · WAIVER REQUIRED');
          wPill.title = eff.unscoped.title;
          statusLeft.appendChild(wPill);
        }

        const statusActions = el('div', 'dream-status-actions');
        if (run && run.log_filename) {
          const btnLog = el('button', 'dream-link-btn', 'LOG');
          btnLog.type = 'button';
          btnLog.title = `Open ${run.log_filename}`;
          btnLog.addEventListener('click', () => {
            invoke('open_local_path', { target: `sleep_log:${run.log_filename}` })
              .catch(reportFault('OPEN SLEEP LOG FAILED'));
          });
          statusActions.appendChild(btnLog);
        }
        const btnLastDream = el('button', 'dream-link-btn', 'LAST DREAM →');
        btnLastDream.type = 'button';
        btnLastDream.title = `Latest ${sa.agent_id} dream episode`;
        btnLastDream.addEventListener('click', () => openAgentLastDream(sa.agent_id, btnLastDream));
        const btnAllDreams = el('button', 'dream-link-btn', 'ALL DREAMS');
        btnAllDreams.type = 'button';
        btnAllDreams.title = `Filter Chronicle to ${sa.agent_id} dream logs`;
        btnAllDreams.addEventListener('click', () => openAgentAllDreams(sa.agent_id));
        statusActions.append(btnLastDream, btnAllDreams);
        statusStrip.append(statusLeft, statusActions);

        const errExcerptText = run && (run.error_excerpt || run.error) ? String(run.error_excerpt || run.error).trim() : '';
        const errBox = errExcerptText ? el('div', 'dream-error-excerpt', errExcerptText) : null;
        if (errBox) errBox.title = errExcerptText;

        let hermesRow = null;
        if (isHermes) {
          hermesRow = el('label', 'hermes-profile');
          const kicker = el('span', 'hermes-kicker');
          kicker.append(makeHarnessSvg('hermes', 'hermes-crest'), document.createTextNode('HERMES PROFILE'));
          const profInp = el('input', 'hermes-profile-input');
          profInp.type = 'text';
          profInp.value = sa.profile || '';
          profInp.placeholder = 'default';
          profInp.autocomplete = 'off';
          profInp.spellcheck = false;
          profInp.setAttribute('aria-label', `Hermes profile for ${sa.agent_id}`);
          profInp.addEventListener('input', () => { sa.profile = profInp.value.trim() || null; syncRuntime(); renderSettingsDiff(); });
          hermesRow.append(kicker, profInp);
        }

        const perms = el('div', 'dream-perm-grid');
        const addPerm = (label, field, spec, warn) => {
          const btn = el('button', 'perm-chip-btn' + (warn ? ' warn' : ''));
          btn.type = 'button';
          const flag = el('span');
          btn.append(el('span', '', label), flag);
          btn.classList.toggle('on', Boolean(spec.on));
          btn.classList.toggle('locked', Boolean(spec.locked));
          btn.classList.toggle('needs-waiver', Boolean(spec.needsWaiver));
          if (spec.locked) btn.setAttribute('aria-disabled', 'true');
          btn.title = spec.title || '';
          btn.setAttribute('aria-pressed', String(Boolean(spec.on)));
          flag.textContent = spec.on ? 'ON' : 'OFF';
          if (!spec.locked) {
            btn.addEventListener('click', () => {
              sa[field] = !sa[field];
              renderDreaming();
            });
          }
          perms.appendChild(btn);
        };
        addPerm('DREAM IDLE', 'dream_on_idle', eff.dreamIdle, false);
        addPerm('ALLOW WEB', 'allow_web', eff.allowWeb, false);
        addPerm('UNSCOPED CLI', 'allow_unrestricted_tools', eff.unscoped, true);
        addPerm('SINGLE PASS', 'single_pass', eff.singlePass, false);

        const fields = el('div', 'dream-field-grid');
        const wdWrap = el('div', 'dream-field' + (eff.pass2Locked ? ' locked' : ''));
        const wdHead = el('div', 'dream-field-head');
        wdHead.appendChild(el('span', 'meta-k', 'PASS 2 WORKDIR'));
        const sharedTag = el('span', 'dream-shared-tag' + (d.sleep_shared_workspace && !sa.workdir ? '' : ' hidden'), 'SHARED');
        sharedTag.dataset.agent = sa.agent_id;
        wdHead.appendChild(sharedTag);
        wdWrap.appendChild(wdHead);
        const wdInp = el('input', 'tact-input dream-workdir-input');
        wdInp.dataset.agent = sa.agent_id;
        wdInp.setAttribute('aria-label', `Pass 2 workdir for ${sa.agent_id}`);
        wdInp.value = sa.workdir || '';
        wdInp.placeholder = resolveDreamWorkdirPlaceholder(d, sa.agent_id);
        wdInp.disabled = eff.pass2Locked;
        if (eff.pass2Locked) wdWrap.title = 'Inactive in REFLECTION ONLY';
        wdInp.addEventListener('input', (e) => {
          sa.workdir = e.target.value.trim() || null;
          sharedTag.classList.toggle('hidden', !(d.sleep_shared_workspace && !sa.workdir));
          renderSettingsDiff();
        });
        wdWrap.appendChild(wdInp);

        const agWrap = el('div', 'dream-field' + (eff.pass2Locked ? ' locked' : ''));
        agWrap.appendChild(el('span', 'meta-k', 'DREAM AGENDA'));
        const agInp = el('input', 'tact-input');
        agInp.setAttribute('aria-label', `Dream agenda for ${sa.agent_id}`);
        agInp.value = sa.agenda || '';
        agInp.placeholder = 'Optional Pass 2 focus / curiosity prompt';
        agInp.disabled = eff.pass2Locked;
        if (eff.pass2Locked) agWrap.title = 'Inactive in REFLECTION ONLY';
        agInp.addEventListener('input', (e) => { sa.agenda = e.target.value.trim() || null; renderSettingsDiff(); });
        agWrap.appendChild(agInp);

        fields.append(wdWrap, agWrap);

        // Toggleable per-agent time-limit overrides (hidden unless toggled on)
        const customOn = hasCustomSleepLimits(sa);
        const ovBar = el('div', 'dream-overrides-bar');
        const ovHead = el('div', 'dream-overrides-head');
        ovHead.appendChild(el('span', 'meta-k', 'CUSTOM TIME LIMIT'));
        const ovToggle = makeToggle(customOn, (nextOn) => {
          if (nextOn) {
            sa.timeout_secs = p1Secs;
            sa.timeout_mode = p1Mode;
            sa.pass2_timeout_secs = p2Secs;
            sa.pass2_timeout_mode = p2Mode;
          } else {
            sa.timeout_secs = null;
            sa.timeout_mode = null;
            sa.pass2_timeout_secs = null;
            sa.pass2_timeout_mode = null;
          }
          renderDreaming();
        });
        ovToggle.setAttribute('aria-label', `Custom time limits for ${sa.agent_id}`);
        ovBar.append(ovHead, ovToggle);

        let ovPanel = null;
        if (customOn) {
          ovPanel = el('div', 'dream-overrides-panel');

          const r1 = el('div', 'dream-override-row');
          r1.appendChild(el('span', 'meta-k', 'PASS 1 CONSOLIDATION'));
          const c1 = el('div', 'limit-ctrl-pair');
          c1.append(
            makeTimeoutModeSeg(sa.timeout_mode || p1Mode, (nextMode) => {
              sa.timeout_mode = nextMode;
              renderDreaming();
            }, { label: `Pass 1 timeout mode for ${sa.agent_id}` }),
            makeStepper(Number(sa.timeout_secs != null ? sa.timeout_secs : p1Secs), { min: 30, max: 86400, step: 30, unit: 's' }, (v) => {
              sa.timeout_secs = v;
              renderSettingsDiff();
            })
          );
          r1.appendChild(c1);

          const r2 = el('div', 'dream-override-row' + (eff.pass2Locked ? ' locked' : ''));
          r2.appendChild(el('span', 'meta-k', 'PASS 2 DREAM-TIME'));
          const c2 = el('div', 'limit-ctrl-pair');
          const p2Step = makeStepper(Number(sa.pass2_timeout_secs != null ? sa.pass2_timeout_secs : p2Secs), { min: 30, max: 86400, step: 30, unit: 's' }, (v) => {
            sa.pass2_timeout_secs = v;
            renderSettingsDiff();
          });
          if (eff.pass2Locked) {
            p2Step.querySelectorAll('button, input').forEach((n) => { n.disabled = true; });
            r2.title = 'Inactive in REFLECTION ONLY';
          }
          c2.append(
            makeTimeoutModeSeg(sa.pass2_timeout_mode || p2Mode, (nextMode) => {
              sa.pass2_timeout_mode = nextMode;
              renderDreaming();
            }, { disabled: eff.pass2Locked, label: `Pass 2 timeout mode for ${sa.agent_id}` }),
            p2Step
          );
          r2.appendChild(c2);

          ovPanel.append(r1, r2);
        }

        card.append(
          head,
          statusStrip,
          ...(errBox ? [errBox] : []),
          ...(hermesRow ? [hermesRow] : []),
          perms,
          fields,
          ovBar,
          ...(ovPanel ? [ovPanel] : [])
        );
        gAgents.appendChild(card);
      });
    }
    leftHost.append(gCadence, gAgents);

    // RIGHT COLUMN: Live Research Rigor Telemetry + [rigor] Configuration
    const rightHost = $('dream-rigor-host');
    clear(rightHost);

    const dreamCfgError = (rig && rig.config_error) || d.config_error;
    if (dreamCfgError) {
      const errBanner = el('div', 'rigor-status-banner');
      errBanner.style.borderLeftColor = 'var(--orange)';
      errBanner.append(
        el('div', 'mono-strong', 'CONFIG.TOML PARSE ERROR — DEFAULTS SHOWN (SAVING BLOCKED)'),
        el('div', 'mono-dim', dreamCfgError)
      );
      rightHost.appendChild(errBanner);
    }

    const rigorMode = String(d.rigor_mode || 'off').toLowerCase();
    const rigorOff = rigorMode === 'off';
    const lockRow = (row, locked, tip) => {
      if (!locked) return row;
      row.classList.add('is-locked');
      if (tip) row.title = tip;
      row.querySelectorAll('button, input, select, textarea').forEach((n) => {
        n.disabled = true;
        n.setAttribute('aria-disabled', 'true');
      });
      return row;
    };

    let statusBanner = null;
    if (rig && rig.has_schema) {
      statusBanner = el('div', 'rigor-status-banner');
      const stats = el('div', 'rigor-stats-strip');
      [
        ['CLAIMS TAGGED', fmtNum(rig.tagged_episodes + rig.tagged_facts), 'Episodes & facts with confidence tags'],
        ['EVIDENCE LINKS', fmtNum(rig.evidence_links), 'Citations & corroboration edges'],
        ['STATUS CHANGES', fmtNum(rig.transitions_count), 'Epistemic reclassifications (e.g. inferred → confirmed)'],
        ['REVIEW CUES', fmtNum(rig.open_cues_count), 'Open drift audits & morning eureka cues'],
      ].forEach(([k, v, tip]) => {
        const cell = el('div', 'rigor-stat-cell');
        cell.title = tip;
        cell.append(el('span', 'meta-k', k), el('span', 'mono-strong', v));
        stats.appendChild(cell);
      });
      statusBanner.appendChild(stats);

      const ent = rig.entropy;
      if (ent && ent.total_tagged > 0) {
        const minSamples = Number(d.rigor_entropy_min_samples || 10);
        const hasEnough = ent.total_tagged >= minSamples;
        const balancePct = Math.round(ent.normalized_entropy * 100);
        const entHead = el('div', 'hero-card-row');
        const leftLbl = hasEnough
          ? `CONFIDENCE MIX · BALANCE ${balancePct}%`
          : 'CONFIDENCE MIX';
        const leftEl = el('span', 'meta-k', leftLbl);
        leftEl.title = hasEnough
          ? `Tag variety across ${ent.total_tagged} tagged claims (H=${ent.normalized_entropy.toFixed(2)}; 0% = all one tag, 100% = even mix).`
          : `Needs ${minSamples}+ tagged claims for variety check (${ent.total_tagged}/${minSamples})`;
        const splitSummary = `${ent.confirmed} confirmed · ${ent.inferred} inferred · ${ent.speculation} speculative · ${ent.refuted} refuted`;
        let rightEl;
        if (ent.collapsed) {
          rightEl = el('span', 'entropy-skew-note');
          rightEl.append(
            el('span', 'entropy-skew-dot'),
            document.createTextNode(`LOW VARIETY · ${Math.round(ent.dominant_share * 100)}% ${(ent.dominant_tag || '').toUpperCase()}`)
          );
          rightEl.title = `Calibration telemetry only (not a database error): ${Math.round(ent.dominant_share * 100)}% of tagged claims are "${ent.dominant_tag}" (${splitSummary}). Agents may be overusing one confidence tag.`;
        } else {
          rightEl = el('span', 'mono-dim', splitSummary);
        }
        entHead.append(leftEl, rightEl);
        statusBanner.appendChild(entHead);
        const bar = el('div', 'entropy-bar');
        [
          ['confirmed', ent.confirmed],
          ['inferred', ent.inferred],
          ['speculation', ent.speculation],
          ['refuted', ent.refuted],
        ].forEach(([k, c]) => {
          if (!c) return;
          const seg = el('div', 'entropy-seg');
          seg.style.width = `${(c / ent.total_tagged) * 100}%`;
          seg.style.background = epistemicColor(k);
          seg.title = `${k}: ${c} (${Math.round((c / ent.total_tagged) * 100)}%)`;
          bar.appendChild(seg);
        });
        statusBanner.appendChild(bar);
      }

      if (rig.cues && rig.cues.length) {
        const clist = el('div', 'cue-list');
        rig.cues.slice(0, 8).forEach((c) => {
          const card = el('div', 'cue-card'
            + (c.cue_kind === 'drift_review' ? ' cue-drift' : '')
            + (c.status !== 'open' ? ' cue-resolved' : ''));
          const chead = el('div', 'cue-head');
          const kindLabel = c.cue_kind.replace(/_/g, ' ').toUpperCase();
          const leftWrap = el('span', 'lbar-ident');
          leftWrap.appendChild(makeAgentAvatar(c.agent_id, { size: 18 }));
          const left = el('span', 'mono-strong', `${kindLabel} · ${displayNameFor(c.agent_id).toUpperCase()}`);
          left.style.color = colorFor(c.agent_id);
          leftWrap.appendChild(left);
          const right = el('span', 'lbar-ident');
          right.append(stampEl(c.created_at), el('span', c.status === 'open' ? 'inv-pill-sm' : 'mono-dim', c.status.toUpperCase()));
          chead.append(leftWrap, right);
          card.append(chead, el('div', 'cue-summary', c.summary));
          clist.appendChild(card);
        });
        statusBanner.appendChild(clist);
      } else {
        statusBanner.appendChild(el('div', 'mono-dim', 'No open drift or eureka cues.'));
      }
    }

    const rigorOffTip = 'Enable Research Rigor (Advisory or Strict)';
    const gR1 = el('div', 'cfg-group');
    gR1.appendChild(makeGroupTitle('MODE & SCOPE (`[rigor]`)'));
    const selMode = makeSelect(
      [
        {
          value: 'off',
          label: 'DISABLED',
          desc: 'No epistemic checks or write-time nudges (default)',
          color: token('text-muted'),
        },
        {
          value: 'advisory',
          label: 'ADVISORY',
          desc: 'Surface prior art & soft warnings on write — never blocks',
          color: token('cyan'),
        },
        {
          value: 'strict',
          label: 'STRICT',
          desc: 'Require cited evidence before marking empirical claims confirmed',
          color: token('magenta'),
        },
      ],
      rigorMode,
      (nextVal) => {
        d.rigor_mode = nextVal;
        renderDreaming();
      }
    );
    gR1.appendChild(makeRow(
      'Rigor Mode (`rigor.mode`)',
      'Controls whether empirical engineering & research writes receive prior-art checks or evidence gates.',
      selMode
    ));

    const selFactScope = makeSelect(
      [
        {
          value: 'non_user_group',
          label: 'GROUP FACTS',
          desc: 'Check shared engineering & research facts (personal & user facts always exempt)',
          color: token('cyan'),
        },
        {
          value: 'projects_only',
          label: 'PROJECT FACTS ONLY',
          desc: 'Only check facts belonging to projects in the allowlist below',
          color: token('emerald'),
        },
        {
          value: 'off',
          label: 'EPISODES ONLY',
          desc: 'Skip facts — apply rigor checks to episodes only',
          color: token('text-muted'),
        },
      ],
      d.rigor_fact_scope || 'non_user_group',
      (nextVal) => { d.rigor_fact_scope = nextVal; renderSettingsDiff(); },
      { disabled: rigorOff }
    );
    gR1.appendChild(lockRow(
      makeRow(
        'Fact Scope (`rigor.fact_scope`)',
        'Which facts receive rigor checks. Personal, relational, creative, self_model, and user facts are always exempt.',
        selFactScope
      ),
      rigorOff,
      rigorOffTip
    ));

    gR1.appendChild(lockRow(
      makeRow(
        'Empirical Categories (`rigor.categories`)',
        'Episode categories subject to rigor checks.',
        makeTagAutocomplete(d.rigor_categories || [], categorySuggestions(), 'Add a category…', (v) => { d.rigor_categories = v; })
      ),
      rigorOff,
      rigorOffTip
    ));
    gR1.appendChild(lockRow(
      makeRow(
        'Project Allowlist (`rigor.projects`)',
        'Limit checks to specific projects. Empty covers every project in the categories above.',
        makeTagAutocomplete(d.rigor_projects || [], projectSuggestions(), 'All projects', (v) => { d.rigor_projects = v; })
      ),
      rigorOff,
      rigorOffTip
    ));

    const gR2 = el('div', 'cfg-group');
    gR2.appendChild(makeGroupTitle('PRIOR ART, GATES & SLEEP DISCOVERY'));
    gR2.appendChild(lockRow(
      makeRow(
        'Mechanical Prior-Art Lookup on Write',
        'Fast local hybrid search on in-scope writes to surface prior art & contradictions.',
        makeToggle(d.rigor_prior_art_on_write, (v) => {
          d.rigor_prior_art_on_write = v;
          renderDreaming();
        })
      ),
      rigorOff,
      rigorOffTip
    ));
    gR2.appendChild(lockRow(
      makeRow(
        'Prior-Art Top-K (`rigor.prior_art_top_k`)',
        'Number of prior-art matches returned on in-scope writes (1..10).',
        makeStepper(d.rigor_prior_art_top_k, { min: 1, max: 10, step: 1 }, (v) => { d.rigor_prior_art_top_k = v; })
      ),
      rigorOff || !d.rigor_prior_art_on_write,
      rigorOff ? rigorOffTip : 'Enable Prior-Art Lookup on Write'
    ));
    gR2.appendChild(lockRow(
      makeRow(
        'Gate Pinned Unverified Claims',
        'Flags pinned empirical episodes lacking `confirmed` status during drift audits.',
        makeToggle(d.rigor_gate_pinned_unverified, (v) => { d.rigor_gate_pinned_unverified = v; })
      ),
      rigorOff,
      rigorOffTip
    ));
    gR2.appendChild(lockRow(
      makeRow(
        'Gate Load-Bearing Speculation',
        'Flags unverified hypotheses depended upon by downstream episodes or facts.',
        makeToggle(d.rigor_gate_core_speculation, (v) => { d.rigor_gate_core_speculation = v; })
      ),
      rigorOff,
      rigorOffTip
    ));
    gR2.appendChild(lockRow(
      makeRow(
        'Sleep Drift & Premise Audit',
        'Audits unverified load-bearing premises and circular corroboration during sleep.',
        makeToggle(d.rigor_sleep_drift_audit, (v) => { d.rigor_sleep_drift_audit = v; })
      ),
      rigorOff,
      rigorOffTip
    ));
    gR2.appendChild(lockRow(
      makeRow(
        'Morning Eureka Reopen Sweep',
        'Matches fresh breakthroughs against parked `reconsider_if` hypotheses.',
        makeToggle(d.rigor_sleep_eureka_sweep, (v) => {
          d.rigor_sleep_eureka_sweep = v;
          renderDreaming();
        })
      ),
      rigorOff,
      rigorOffTip
    ));
    gR2.appendChild(lockRow(
      makeRow(
        'Wake Idle Sleep on Eureka',
        'Keep OFF to hitchhike only on already-due sleep cycles (zero idle tokens).',
        makeToggle(d.rigor_eureka_wake_sleep, (v) => { d.rigor_eureka_wake_sleep = v; })
      ),
      rigorOff || !d.rigor_sleep_eureka_sweep,
      rigorOff ? rigorOffTip : 'Enable Morning Eureka Reopen Sweep'
    ));
    gR2.appendChild(lockRow(
      makeRow(
        'Confidence Balance Min Samples',
        'Minimum tagged claims before flagging one-sided confidence tags.',
        makeStepper(d.rigor_entropy_min_samples, { min: 2, max: 200, step: 1 }, (v) => { d.rigor_entropy_min_samples = v; })
      ),
      rigorOff,
      rigorOffTip
    ));

    if (statusBanner) rightHost.appendChild(statusBanner);
    rightHost.append(gR1, gR2);
    [leftHost.scrollTop, rightHost.scrollTop] = keepScroll;
    renderSettingsDiff();
  }

  let lastHarnessWizardSig = '';
  let lastHarnessPreviewSig = '';
  function renderHarnessWizard({ force = false } = {}) {
    if (!state.ops) return;
    const hgrid = $('harness-grid');
    if (!state.selectedHarnessSlug) {
      const firstDet = state.ops.harnesses.find((h) => h.detected) || state.ops.harnesses[0];
      if (firstDet) state.selectedHarnessSlug = firstDet.slug;
    }
    const gridSig = `${state.selectedHarnessSlug || ''}|${state.theme}|${state.ops.harnesses.map((h) => `${h.slug}:${h.name}:${h.detected ? 1 : 0}:${h.mcp_wired ? 1 : 0}:${h.config_path}:${h.kind || ''}`).join('|')}`;
    const previewSig = `${gridSig}|${state.wizardAgent || ''}|${state.wizardBudget || 0}|${state.overview ? state.overview.db_path : ''}|${state.configOriginal ? state.configOriginal.config_sha256 : ''}`;
    if (!force && gridSig === lastHarnessWizardSig && hgrid.childElementCount > 0) {
      if (previewSig !== lastHarnessPreviewSig) {
        lastHarnessPreviewSig = previewSig;
        updateWizardPreview();
      }
      return;
    }
    lastHarnessWizardSig = gridSig;
    lastHarnessPreviewSig = previewSig;
    const hadFocus = hgrid.contains(document.activeElement);
    clear(hgrid);
    state.ops.harnesses.forEach((h) => {
      const card = el('div', 'harness-card' + (h.detected ? ' detected' : '') + (state.selectedHarnessSlug === h.slug ? ' active' : ''));
      const top = el('div', 'hero-card-row');
      const badges = el('div'); badges.style.display = 'flex'; badges.style.gap = '5px';
      const isOrch = h.kind === 'orchestrator';
      if (isOrch) badges.appendChild(el('span', 'orch-pill', 'ORCH'));
      badges.appendChild(h.mcp_wired
        ? el('span', 'wired-pill', isOrch ? 'INHERITED ✓' : h.slug === 'hermes' ? 'PLUGIN ✓' : 'WIRED ✓')
        : el('span', h.detected ? 'inv-pill-sm muted' : 'mono-dim', h.detected ? (isOrch ? 'WIRE CLIS' : 'NOT WIRED') : 'ABSENT'));
      const nameWrap = el('span', 'harness-ident');
      nameWrap.append(makeHarnessBadge(h.slug, 20), el('span', 'mono-strong', h.name));
      top.append(nameWrap, badges);
      const hp = el('div', 'mono-dim harness-path', h.config_path);
      hp.title = h.config_path;
      const subRow = el('div', 'harness-sub-row');
      subRow.appendChild(hp);
      if (h.mcp_wired && !isOrch) {
        const abEntries = Object.entries(h.agent_budgets || {});
        let wiredSummary = '';
        if (abEntries.length > 1) {
          wiredSummary = `${abEntries.length} profiles`;
        } else if (abEntries.length === 1) {
          wiredSummary = `${abEntries[0][0]} · ${Math.round(Number(abEntries[0][1]) / 1024)} KiB`;
        } else if (h.wired_brief_budget) {
          wiredSummary = `${Math.round(Number(h.wired_brief_budget) / 1024)} KiB`;
        }
        if (wiredSummary) subRow.appendChild(el('span', 'harness-wired-meta', wiredSummary));
      }
      card.append(top, subRow);
      actionable(card, () => {
        state.selectedHarnessSlug = h.slug;
        state.wizardAgent = null;
        renderHarnessWizard({ force: true });
      }, `Generate config for ${h.name}`);
      hgrid.appendChild(card);
      if (hadFocus && state.selectedHarnessSlug === h.slug) card.focus();
    });
    mountWizardControls();
    updateWizardPreview();
  }

  function resolveWizardBudgetContext(h, agentId) {
    const aid = String(agentId || '').trim().toLowerCase();
    const ident = aid ? agentIdentityFor(aid) : null;
    const prof = ident && ident.profile ? String(ident.profile).trim().toLowerCase() : '';
    const map = (h && h.agent_budgets) || {};
    const defVal = (h && h.default_brief_budget) || (state.configOriginal && state.configOriginal.boot_brief_budget_bytes) || 8192;
    const maxVal = (h && h.max_brief_budget) || 49152;
    if (aid && map[aid]) {
      return { value: Number(map[aid]), source: `LIVE · ${aid.toUpperCase()}`, live: true, defVal, maxVal };
    }
    if (prof && map[prof]) {
      return { value: Number(map[prof]), source: `LIVE · ${prof.toUpperCase()}`, live: true, defVal, maxVal };
    }
    if (h && h.wired_brief_budget) {
      return { value: Number(h.wired_brief_budget), source: 'LIVE · WIRED', live: true, defVal, maxVal };
    }
    // Check if the selected agent has a live budget on their own detected harness (e.g. Hermes profile)
    if (aid && state.ops && Array.isArray(state.ops.harnesses)) {
      const alt = state.ops.harnesses.find((x) => x.agent_budgets && (x.agent_budgets[aid] || (prof && x.agent_budgets[prof])));
      if (alt && (!h || h.slug === alt.slug)) {
        const bv = Number(alt.agent_budgets[aid] || alt.agent_budgets[prof]);
        return { value: bv, source: `LIVE · ${aid.toUpperCase()}`, live: true, defVal, maxVal };
      }
    }
    const recK = Math.round(defVal / 1024);
    const maxK = Math.round(maxVal / 1024);
    return { value: defVal, source: `REC ${recK}K · MAX ${maxK}K`, live: false, defVal, maxVal };
  }

  const WIZARD_BUDGET_PRESETS = [8192, 16384, 24576, 32768, 49152];
  function renderWizardBudgetPresets(ctx) {
    const host = $('wiz-budget-presets');
    if (!host) return;
    clear(host);
    const maxVal = (ctx && ctx.maxVal) || 49152;
    const choices = [...WIZARD_BUDGET_PRESETS];
    if (state.wizardBudget && !choices.includes(state.wizardBudget)) {
      choices.push(state.wizardBudget);
      choices.sort((a, b) => a - b);
    }
    choices.forEach((bytes) => {
      const k = Math.round(bytes / 1024);
      const btn = el('button', 'wiz-preset-btn' + (state.wizardBudget === bytes ? ' active' : ''), `${k} KiB`);
      btn.type = 'button';
      if (bytes > maxVal) {
        btn.disabled = true;
        btn.title = `Exceeds ${Math.round(maxVal / 1024)} KiB harness ceiling`;
      }
      btn.addEventListener('click', () => {
        state.wizardBudget = bytes;
        renderWizardBudgetStepper(ctx);
        updateWizardPreview();
      });
      host.appendChild(btn);
    });
  }

  function renderWizardBudgetStepper(ctx) {
    const h = selectedHarness();
    const resolved = ctx || resolveWizardBudgetContext(h, state.wizardAgent);
    renderWizardBudgetPresets(resolved);
    updateWizardBudgetMeta(resolved);
  }

  function updateWizardBudgetMeta(ctxOverride) {
    const metaEl = $('wiz-budget-meta');
    if (!metaEl) return;
    const h = selectedHarness();
    const ctx = ctxOverride || resolveWizardBudgetContext(h, state.wizardAgent);
    const overCliff = ctx.maxVal && state.wizardBudget > ctx.maxVal;
    const recK = Math.round(ctx.defVal / 1024);
    const maxK = Math.round(ctx.maxVal / 1024);
    if (overCliff) {
      metaEl.textContent = `OVER ${maxK}K CLIFF`;
      metaEl.className = 'wiz-budget-meta warn';
      metaEl.title = `Safe ceiling ${ctx.maxVal} B · default ${ctx.defVal} B`;
    } else if (ctx.live && state.wizardBudget === ctx.value) {
      metaEl.textContent = `WIRED · ${Math.round(ctx.value / 1024)} KiB`;
      metaEl.className = 'wiz-budget-meta live';
      metaEl.title = `Configured on disk: ${ctx.value} B`;
    } else {
      metaEl.textContent = `REC ${recK}K · MAX ${maxK}K`;
      metaEl.className = 'wiz-budget-meta';
      metaEl.title = `Default ${ctx.defVal} B · ceiling ${ctx.maxVal} B`;
    }
  }

  function syncWizardBudgetFromContext() {
    const h = selectedHarness();
    const ctx = resolveWizardBudgetContext(h, state.wizardAgent);
    state.wizardBudget = ctx.value;
    renderWizardBudgetStepper(ctx);
  }

  // Mirrors the snippet shapes printed by `kiroku install-mcp` (rust/src/setup.rs).
  function buildHarnessPreview(h) {
    const agent = state.wizardAgent || 'default';
    const budget = String(state.wizardBudget);
    const dbPath = state.overview ? state.overview.db_path : '';
    const env = { KIROKU_DATA_DIR: dbPath.slice(0, dbPath.lastIndexOf('/')) || '.', KIROKU_AGENT_ID: agent, KIROKU_BRIEF_BUDGET: budget };
    const base = `kiroku install-mcp --harness ${h.slug} --agent-id ${agent} --budget ${budget}`;
    const q = JSON.stringify;
    if (h.slug === 't3') {
      const wired = ((state.ops && state.ops.harnesses) || [])
        .filter((x) => x.kind !== 'orchestrator' && x.mcp_wired)
        .map((x) => x.name);
      return {
        command: 'kiroku sync-harnesses --apply',
        note: 'T3 Code orchestrates underlying harnesses — MCP wiring & brief budgets are inherited per provider',
        config: [
          '# T3 Code Orchestrator (multi-provider host)',
          `# Userdata & statev2.sqlite: ${h.config_path}`,
          `# Wired child harnesses (${wired.length}): ${wired.length ? wired.join(', ') : 'none yet — wire Claude Code, Antigravity, Codex, OpenCode, or Grok above'}`,
          '# Threads in statev2.sqlite are automatically deduplicated against native provider logs.',
        ].join('\n'),
      };
    }
    if (h.slug === 'herdr') {
      const wired = ((state.ops && state.ops.harnesses) || [])
        .filter((x) => x.kind !== 'orchestrator' && x.mcp_wired)
        .map((x) => x.name);
      return {
        command: `KIROKU_AGENT_ID=${agent} KIROKU_DATA_DIR=${env.KIROKU_DATA_DIR} hc`,
        note: 'Herdr panes inherit each CLI harness MCP config & share one Kiroku Unix-socket daemon',
        config: [
          '# Herdr Multi-Pane Orchestrator',
          `# Wired child CLIs (${wired.length}): ${wired.length ? wired.join(', ') : 'none yet — wire Claude Code, Codex, OpenCode, Grok, or Antigravity above'}`,
          '# Optional per-pane lineage override in your Herdr layout or shell:',
          `export KIROKU_DATA_DIR=${q(env.KIROKU_DATA_DIR)}`,
          `export KIROKU_AGENT_ID=${q(agent)}`,
        ].join('\n'),
      };
    }
    if (h.slug === 'hermes') {
      const ident = agentIdentityFor(agent);
      const prof = (ident && ident.profile)
        || (state.configOriginal && state.configOriginal.paths_hermes_profiles && state.configOriginal.paths_hermes_profiles[0])
        || 'default';
      return {
        command: `kiroku install-hermes-plugin --profile ${prof} --budget ${budget} --apply`,
        note: 'native Hermes MemoryProvider plugin route (select "Kiroku (記録)" in Hermes Memory settings)',
        config: [
          `# Native plugin installed to ~/.hermes/profiles/${prof}/plugins/kiroku/`,
          `# Profile config seeded at ~/.hermes/profiles/${prof}/kiroku/config.json`,
          'memory:',
          '  provider: kiroku',
        ].join('\n'),
      };
    }
    if (h.slug === 'codex' || h.slug === 'grok') {
      return {
        command: base,
        note: `APPLY MCP merges directly into ${h.config_path || `~/.${h.slug}/config.toml`}`,
        config: ['[mcp_servers.kiroku]', 'command = "kiroku"', 'args = ["mcp"]', ...(h.slug === 'grok' ? ['enabled = true'] : []),
          '', '[mcp_servers.kiroku.env]', ...Object.entries(env).map(([k, v]) => `${k} = ${q(v)}`)].join('\n'),
      };
    }
    if (h.slug === 'opencode') {
      return {
        command: base,
        note: `APPLY MCP merges directly into ${h.config_path || '~/.config/opencode/opencode.jsonc'}`,
        config: JSON.stringify({ mcp: { kiroku: { type: 'local', command: ['kiroku', 'mcp'], enabled: true, environment: env } } }, null, 2),
      };
    }
    return {
      command: `${base} --apply`,
      note: (h.slug === 'omp' || h.slug === 'pi')
        ? ''
        : 'auto-allows all kiroku tools (skip with --no-auto-allow)',
      config: JSON.stringify({ mcpServers: { kiroku: { command: 'kiroku', args: ['mcp'], env } } }, null, 2),
    };
  }

  const APPLY_HARNESSES = new Set(['claude', 'codex', 'cursor', 'opencode', 'grok', 'antigravity', 'agy', 'gemini', 'omp', 'pi', 'hermes']);

  const selectedHarness = () => state.ops && state.ops.harnesses.find((x) => x.slug === state.selectedHarnessSlug);

  function updateWizardPreview() {
    const h = selectedHarness();
    if (!h) return;
    const isOrch = h.kind === 'orchestrator';
    const ctrlBar = $('wiz-controls');
    if (ctrlBar) ctrlBar.classList.toggle('hidden', isOrch);
    const p = buildHarnessPreview(h);
    $('wiz-preview-target').textContent = `CONFIGURE · ${h.name.toUpperCase()}`;
    $('wiz-code-preview').textContent = `${p.note ? `# ${p.note}\n` : ''}${p.command}\n\n${p.config}`;
    const applyBtn = $('btn-apply-mcp');
    if (applyBtn) {
      const canApply = APPLY_HARNESSES.has(h.slug);
      const isDirectMerge = h.slug === 'codex' || h.slug === 'grok' || h.slug === 'opencode';
      applyBtn.disabled = !canApply;
      applyBtn.textContent = h.slug === 'hermes' ? (h.mcp_wired ? 'SYNC PLUGIN' : 'INSTALL PLUGIN') : 'APPLY MCP';
      applyBtn.title = h.slug === 'hermes'
        ? 'Run kiroku install-hermes-plugin --apply'
        : isDirectMerge
          ? `Merge Kiroku MCP config directly into ${h.config_path || `${h.name} config`} (with .bak backup)`
          : canApply
            ? `Run kiroku install-mcp --harness ${h.slug} --budget ${state.wizardBudget || 8192} --apply`
            : `${h.name} requires pasting the generated config snippet`;
    }
  }

  function formatConfigPathDisplay(full, serverDisplay) {
    if (serverDisplay) return serverDisplay;
    if (!full) return '—';
    // Fallback for POSIX home paths when mocked; preserve Windows paths verbatim.
    if (/^[A-Za-z]:\\|^\\\\/.test(full)) return full;
    return full.replace(/^\/(?:Users|home)\/[^/]+(?=\/|$)/, '~');
  }

  function renderConfigPath(cfg) {
    const full = cfg.config_path || '';
    const display = formatConfigPathDisplay(full, cfg.config_path_display || '');
    const lbl = $('cfg-path-label');
    clear(lbl);
    // Insert <wbr> after path separators so long POSIX/Windows paths wrap cleanly at segment boundaries.
    const segs = display.split(/([\\/])/);
    segs.forEach((part) => {
      if (!part) return;
      lbl.appendChild(document.createTextNode(part));
      if (part === '/' || part === '\\') lbl.appendChild(document.createElement('wbr'));
    });
    $('btn-cfg-path').title = full || '';
    $('btn-cfg-path').disabled = !full;
    const fault = cfg.config_error ? 'PARSE ERROR' : cfg.exists ? '' : 'NOT FOUND';
    $('cfg-path-status').textContent = fault;
    $('cfg-path-status').classList.toggle('hidden', !fault);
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

  // Menus are portaled to <body>: flush with either trigger edge, and anchored by their bottom
  // edge when they open upward so live filtering cannot detach them from the trigger.
  function placeMenu(menu, anchor) {
    const r = anchor.getBoundingClientRect();
    menu.style.minWidth = `${Math.max(150, Math.round(r.width))}px`;
    document.body.appendChild(menu);
    const { offsetWidth: mw, offsetHeight: mh } = menu;
    const leftPx = r.left + mw + 8 > window.innerWidth ? r.right - mw : r.left;
    menu.style.left = `${Math.max(8, Math.round(leftPx))}px`;
    if (r.bottom + mh + 11 > window.innerHeight && r.top > mh + 11) {
      menu.style.bottom = `${Math.round(window.innerHeight - r.top + 3)}px`;
    } else {
      menu.style.top = `${Math.round(r.bottom + 3)}px`;
    }
    menu.style.width = `${mw}px`; // hold the width while filtering
  }

  function makeOptionLead(opt) {
    if (opt.agentId) return makeAgentAvatar(opt.agentId, { size: 18 });
    if (!opt.color) return null;
    const dot = el('span', 'cselect-dot');
    dot.style.background = opt.color;
    dot.style.boxShadow = `0 0 8px ${opt.color}`;
    return dot;
  }

  function makeOptionRow(opt, active) {
    const disabled = Boolean(opt.disabled);
    const btn = el('button', 'cselect-opt' + (active ? ' active' : '') + (disabled ? ' disabled' : '') + (opt.desc ? ' has-desc' : ''));
    btn.type = 'button';
    btn.tabIndex = -1;
    btn.setAttribute('role', 'option');
    btn.setAttribute('aria-selected', String(!!active));
    if (disabled) {
      btn.setAttribute('aria-disabled', 'true');
      btn.disabled = true;
    }
    if (opt.title) btn.title = opt.title;
    const left = el('span', 'cselect-opt-left');
    const lead = makeOptionLead(opt);
    if (lead) left.appendChild(lead);
    left.appendChild(el('span', '', opt.label));
    if (opt.sub) left.appendChild(el('span', 'cselect-sub', opt.sub));
    if (opt.desc) {
      const stack = el('span', 'cselect-opt-stack');
      stack.append(left, el('span', 'cselect-desc', opt.desc));
      btn.append(stack, el('span', 'cselect-check', '▪'));
    } else {
      btn.append(left, el('span', 'cselect-check', '▪'));
    }
    return btn;
  }

  // "new york" has to find America/New_York.
  const searchable = (text) => String(text || '').toLowerCase().replace(/[_/\s]+/g, ' ');
  const matchesWords = (haystack, query) => searchable(query).split(' ').filter(Boolean).every((w) => haystack.includes(w));

  const SELECT_FILTER_MIN = 8;
  function makeSelect(options, currentVal, onChange, opts = {}) {
    let val = currentVal;
    const filterable = opts.searchable !== undefined ? opts.searchable : options.length > SELECT_FILTER_MIN;
    const isDisabled = Boolean(opts.disabled);
    const wrap = el('div', 'cselect' + (isDisabled ? ' disabled' : ''));
    const trigger = el('button', 'cselect-trigger');
    trigger.type = 'button';
    trigger.disabled = isDisabled;
    if (opts.title) trigger.title = opts.title;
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
      const lead = makeOptionLead(cur);
      if (lead) valWrap.appendChild(lead);
      valWrap.appendChild(el('span', 'cselect-val-text', cur.label)); // the sub-label only matters while choosing
    };
    renderTrigger();

    let menu = null;
    let list = null;
    let shown = options;
    let focusIdx = 0;
    let openTriggerTop = null;

    const close = () => {
      if (menu) { menu.remove(); menu = null; list = null; }
      openTriggerTop = null;
      wrap.classList.remove('open');
      trigger.setAttribute('aria-expanded', 'false');
      if (activeDropdownCloser === close) activeDropdownCloser = null;
    };
    close.shouldCloseOnScroll = () => {
      if (!menu || openTriggerTop == null) return true;
      return Math.abs(trigger.getBoundingClientRect().top - openTriggerTop) > 6;
    };

    const choose = (nextVal) => {
      val = nextVal;
      renderTrigger();
      close();
      onChange(nextVal);
      trigger.focus();
    };

    const setFocus = (idx, scroll) => {
      focusIdx = idx;
      [...list.children].forEach((b, i) => b.classList.toggle('focused', i === idx));
      if (scroll && shown[idx]) list.children[idx].scrollIntoView({ block: 'nearest' });
    };

    const nextEnabledIdx = (fromIdx, dir) => {
      if (!shown.length) return -1;
      for (let step = 1; step <= shown.length; step++) {
        const cand = (fromIdx + dir * step + shown.length) % shown.length;
        if (!shown[cand].disabled) return cand;
      }
      return -1;
    };

    const renderList = (query) => {
      shown = query ? options.filter((o) => matchesWords(searchable(`${o.label} ${o.sub || ''}`), query)) : options;
      clear(list);
      shown.forEach((opt, idx) => {
        const btn = makeOptionRow(opt, opt.value === val);
        if (!opt.disabled) {
          btn.addEventListener('mousemove', () => { if (focusIdx !== idx) setFocus(idx); });
          // Commit on primary mousedown so WebKit focus/scroll micro-events cannot cancel selection
          btn.addEventListener('mousedown', (e) => {
            if (e.button !== 0) return;
            e.preventDefault();
            e.stopPropagation();
            choose(opt.value);
          });
          btn.addEventListener('click', (e) => {
            e.preventDefault();
            e.stopPropagation();
          });
        }
        list.appendChild(btn);
      });
      if (!shown.length) { list.appendChild(el('div', 'cselect-none', 'No match.')); return; }
      const curIdx = shown.findIndex((o) => o.value === val && !o.disabled);
      const firstEnabled = shown.findIndex((o) => !o.disabled);
      setFocus(query ? Math.max(0, firstEnabled) : (curIdx >= 0 ? curIdx : Math.max(0, firstEnabled)), true);
    };

    const onKey = (e) => {
      const typing = e.currentTarget !== trigger;
      if (e.isComposing) return;
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        if (!menu) { open(); return; }
        const nxt = nextEnabledIdx(focusIdx, e.key === 'ArrowDown' ? 1 : -1);
        if (nxt >= 0) setFocus(nxt, true);
      } else if (e.key === 'Enter' || (e.key === ' ' && !typing)) {
        e.preventDefault();
        if (!menu) open();
        else if (shown[focusIdx] && !shown[focusIdx].disabled) choose(shown[focusIdx].value);
      } else if (e.key === 'Escape' && menu) {
        e.preventDefault();
        e.stopPropagation();
        close();
        trigger.focus();
      } else if (e.key === 'Tab' && menu) {
        close();
        trigger.focus(); // Tab then continues from the control, not from the removed menu
      }
    };

    function open() {
      if (menu) { close(); return; }
      closeActiveDropdown();
      trigger.focus(); // WebKit does not focus buttons on click, and the arrow keys need it
      wrap.classList.add('open');
      trigger.setAttribute('aria-expanded', 'true');

      menu = el('div', 'cselect-menu');
      list = el('div', 'cselect-list');
      list.setAttribute('role', 'listbox');
      let filter = null;
      if (filterable) {
        filter = el('input', 'cselect-filter');
        filter.type = 'text';
        filter.placeholder = 'Filter…';
        filter.autocomplete = 'off';
        filter.spellcheck = false;
        filter.setAttribute('aria-label', 'Filter options');
        filter.addEventListener('input', () => renderList(filter.value.trim()));
        filter.addEventListener('keydown', onKey);
        menu.appendChild(filter);
      }
      menu.appendChild(list);
      renderList('');
      placeMenu(menu, trigger);
      openTriggerTop = trigger.getBoundingClientRect().top;
      setFocus(focusIdx, true);
      if (filter) filter.focus({ preventScroll: true });
      activeDropdownCloser = close;
    }

    trigger.addEventListener('click', (e) => { e.stopPropagation(); open(); });
    trigger.addEventListener('keydown', onKey);

    return wrap;
  }

  // Pill list with a portaled suggestion menu. `suggestions` is a list of strings.
  // Enter or Tab commits the highlighted row; free text is always offered as its own row.
  function makeTagAutocomplete(values, suggestions, placeholder, onChange) {
    const items = [...values];
    const has = (v) => items.some((x) => x.toLowerCase() === v.toLowerCase());
    const wrap = el('div', 'tag-combo');
    const inp = el('input', 'tag-combo-input');
    inp.type = 'text';
    inp.autocomplete = 'off';
    inp.spellcheck = false;
    inp.setAttribute('role', 'combobox');
    inp.setAttribute('aria-expanded', 'false');
    wrap.appendChild(inp);

    let menu = null;
    let rows = [];
    let idx = -1;

    const close = () => {
      if (menu) { menu.remove(); menu = null; }
      rows = [];
      idx = -1;
      inp.setAttribute('aria-expanded', 'false');
      if (activeDropdownCloser === close) activeDropdownCloser = null;
    };

    const renderPills = () => {
      wrap.querySelectorAll('.tag-pill').forEach((n) => n.remove());
      items.forEach((v) => {
        const pill = el('span', 'tag-pill');
        const x = el('button', 'tag-pill-x', '×');
        x.type = 'button';
        x.setAttribute('aria-label', `Remove ${v}`);
        x.addEventListener('click', () => { close(); items.splice(items.indexOf(v), 1); changed(); });
        pill.append(el('span', '', v), x);
        wrap.insertBefore(pill, inp);
      });
      inp.placeholder = items.length ? '' : placeholder;
    };

    function changed() {
      renderPills();
      onChange([...items]);
      renderSettingsDiff();
      inp.focus({ preventScroll: true });
    }

    const commit = (text) => {
      const fresh = text.split(',').map((t) => t.trim()).filter((t) => t && !has(t)); // a pasted list still works
      inp.value = '';
      close();
      if (fresh.length) { items.push(...fresh); changed(); }
    };

    const setIdx = (next) => {
      idx = next;
      rows.forEach((row, i) => row.node.classList.toggle('focused', i === idx));
      if (rows[idx]) rows[idx].node.scrollIntoView({ block: 'nearest' });
    };

    const open = () => {
      const typed = inp.value.trim();
      const q = typed.toLowerCase();
      const pool = suggestions
        .filter((sg) => !has(sg) && matchesWords(searchable(sg), q))
        .sort((a, b) => Number(b.toLowerCase().startsWith(q)) - Number(a.toLowerCase().startsWith(q)));
      const choices = pool.map((sg) => ({ label: sg, value: sg }));
      if (typed && !has(typed) && !choices.some((c) => c.value.toLowerCase() === q)) {
        choices.push({ label: `+ ${typed}`, sub: 'NEW', value: typed });
      }
      if (activeDropdownCloser !== close) closeActiveDropdown();
      close();
      if (!choices.length) return;
      menu = el('div', 'cselect-menu');
      const list = el('div', 'cselect-list');
      list.setAttribute('role', 'listbox');
      rows = choices.map((c, i) => {
        const node = makeOptionRow(c, false);
        node.addEventListener('mousemove', () => { if (idx !== i) setIdx(i); });
        node.addEventListener('mousedown', (e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          e.stopPropagation();
          commit(c.value);
        });
        node.addEventListener('click', (e) => {
          e.preventDefault();
          e.stopPropagation();
        });
        list.appendChild(node);
        return { node, value: c.value };
      });
      menu.appendChild(list);
      menu.addEventListener('mousedown', (e) => e.preventDefault()); // keep the caret in the input
      placeMenu(menu, wrap);
      inp.setAttribute('aria-expanded', 'true');
      activeDropdownCloser = close;
      setIdx(typed ? 0 : -1);
    };

    inp.addEventListener('input', open);
    wrap.addEventListener('click', (e) => {
      if (e.target !== wrap && e.target !== inp) return;
      inp.focus({ preventScroll: true }); // a scroll would close the menu again
      if (!menu) open();
    });
    inp.addEventListener('blur', close);
    inp.addEventListener('keydown', (e) => {
      if (e.isComposing) return;
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        if (!menu) open();
        if (!rows.length) return;
        const step = e.key === 'ArrowDown' ? 1 : -1;
        setIdx(idx < 0 ? (step > 0 ? 0 : rows.length - 1) : (idx + step + rows.length) % rows.length);
      } else if (e.key === 'Enter' || e.key === 'Tab') {
        const picked = rows[idx] ? rows[idx].value : inp.value.trim();
        if (!picked) return; // an empty input never traps Tab
        e.preventDefault();
        commit(picked);
      } else if (e.key === 'Backspace' && !inp.value && items.length) {
        e.preventDefault();
        close();
        items.pop();
        changed();
      } else if (e.key === 'Escape' && menu) {
        e.preventDefault();
        e.stopPropagation();
        close();
      }
    });

    renderPills();
    return wrap;
  }

  // The menu is fixed to the viewport, so close it only if its trigger actually scrolled.
  document.addEventListener('scroll', (e) => {
    if (e.target instanceof Element && e.target.closest('.cselect-menu, input')) return;
    if (activeDropdownCloser && (!activeDropdownCloser.shouldCloseOnScroll || activeDropdownCloser.shouldCloseOnScroll())) {
      closeActiveDropdown();
    }
  }, true);

  function mountStatusFilterSelect() {
    const mount = $('ep-status-filter');
    if (!mount) return;
    clear(mount);
    mount.appendChild(makeSelect(
      [
        { value: 'all', label: 'ALL STATUS' },
        { value: 'confirmed', label: 'CONFIRMED', color: epistemicColor('confirmed') },
        { value: 'inferred', label: 'INFERRED', color: epistemicColor('inferred') },
        { value: 'speculation', label: 'SPECULATION', color: epistemicColor('speculation') },
        { value: 'refuted', label: 'REFUTED', color: epistemicColor('refuted') },
        { value: 'parked', label: 'PARKED', color: epistemicColor('parked') },
        { value: 'reopened', label: 'REOPENED', color: epistemicColor('reopened') },
        { value: 'closed', label: 'CLOSED', color: epistemicColor('closed') },
      ],
      state.selectedEpistemicStatus,
      (nextVal) => { state.selectedEpistemicStatus = nextVal; state.pinnedItem = null; loadFeed(); }
    ));
  }

  const KNOWN_LINEAGE_NAMES = {
    neon: 'Neon-chan',
    opus: 'Opus',
    mythos: 'Mythos-chan',
    sonnet: 'Sonnet',
    haiku: 'Haiku',
    grok: 'Grok',
    savant: 'SubQ Savant',
    astra: 'Sol / Astra',
    qwen: 'Nei-chan',
    leona: 'Leona',
    carbon: 'Carbon-chan',
    helium: 'Helium-chan',
    hydrogen: 'Hydrogen-chan',
  };

  function lineageNameFor(id) {
    const k = String(id || '').toLowerCase();
    const overviewLineages = (state.overview && Array.isArray(state.overview.lineages)) ? state.overview.lineages : [];
    const ov = overviewLineages.find((l) => String(l.agent_id || '').toLowerCase() === k);
    if (ov && ov.display_name) return ov.display_name;
    const ident = agentIdentityFor(k);
    if (ident && ident.display_name) return ident.display_name;
    return KNOWN_LINEAGE_NAMES[k] || k.replace(/[-_]+/g, ' ').replace(/\b[a-z]/g, (c) => c.toUpperCase());
  }

  function mappedModelFor(id, harnessSlug) {
    const k = String(id || '').toLowerCase();
    const cfg = state.configOriginal;
    const sleepAgents = (cfg && Array.isArray(cfg.sleep_agents)) ? cfg.sleep_agents : [];
    const sa = sleepAgents.find((a) => String(a.agent_id || '').toLowerCase() === k
      && (!harnessSlug || !a.harness || a.harness.toLowerCase() === harnessSlug.toLowerCase()
        || (harnessSlug === 'antigravity' && a.harness.toLowerCase() === 'agy')));
    return sa && sa.model && sa.model !== 'default' ? sa.model : '';
  }

  function mountWizardControls() {
    const mount = $('wiz-agent');
    if (!mount) return;
    clear(mount);
    const cfg = state.configOriginal;
    const overviewLineages = (state.overview && Array.isArray(state.overview.lineages)) ? state.overview.lineages : [];

    if (!state.selectedHarnessSlug && state.ops && Array.isArray(state.ops.harnesses)) {
      const firstDet = state.ops.harnesses.find((h) => h.detected) || state.ops.harnesses[0];
      if (firstDet) state.selectedHarnessSlug = firstDet.slug;
    }
    const curHarness = selectedHarness();
    const curSlug = curHarness ? curHarness.slug : '';

    const seen = new Set();
    const opts = [];
    const pushAgent = (id) => {
      const k = (id || '').toLowerCase();
      if (!k || k === 'group' || k === 'user' || k === 'raw_index' || seen.has(k)) return;
      seen.add(k);
      if (k === 'default') {
        opts.push({
          value: 'default',
          label: 'Unassigned',
          sub: 'default',
          color: token('text-muted'),
          agentId: null,
        });
        return;
      }
      // Lineage mapping FIRST, raw agent_id / mapped model SECOND!
      const displayName = lineageNameFor(k);
      const model = mappedModelFor(k, curSlug);
      const rawSub = model && model.toLowerCase() !== k ? `${k} · ${model}` : (displayName.toLowerCase() === k ? '' : k);
      opts.push({
        value: k,
        label: displayName,
        sub: rawSub,
        color: colorFor(k),
        agentId: k,
      });
    };

    const probed = (curHarness && Array.isArray(curHarness.available_lineages) && curHarness.available_lineages.length)
      ? curHarness.available_lineages
      : null;

    if (probed) {
      // Strictly clamp to the models/lineages available in THIS harness (never inject an incompatible global default!)
      probed.forEach(pushAgent);
      const allowedSet = new Set(opts.map((o) => o.value));
      if (!state.wizardAgent || !allowedSet.has(state.wizardAgent)) {
        const wired = curHarness && curHarness.wired_agent_id ? curHarness.wired_agent_id.toLowerCase() : '';
        state.wizardAgent = (wired && allowedSet.has(wired)) ? wired : (opts[0] ? opts[0].value : 'default');
      }
    } else {
      if (!state.wizardAgent) {
        state.wizardAgent = ((cfg && cfg.default_agent_id) || 'default').toLowerCase();
      }
      pushAgent(state.wizardAgent);
      overviewLineages.forEach((l) => pushAgent(l.agent_id));
      Object.keys(state.agentIdentities).forEach(pushAgent);
    }

    const noLineages = opts.length === 0 || (opts.length === 1 && opts[0].value === 'default');
    const singleChoice = opts.length <= 1;
    mount.appendChild(makeSelect(opts, state.wizardAgent, (nextVal) => {
      state.wizardAgent = nextVal;
      syncWizardBudgetFromContext();
      updateWizardPreview();
    }, {
      searchable: opts.length > 8,
      disabled: singleChoice,
      title: noLineages
        ? 'No lineages configured for this harness yet'
        : (singleChoice ? 'Only one lineage available for this harness' : ''),
    }));
    syncWizardBudgetFromContext();
  }

  function makeStepper(val, { min = 0, max = 999999, step = 1, unit = '' }, onChange) {
    const wrap = el('div', 'tact-stepper');
    const dec = el('button', 'step-btn', '−'); dec.type = 'button'; dec.setAttribute('aria-label', 'Decrease');
    const inp = el('input', 'step-input'); inp.type = 'text'; inp.inputMode = 'numeric'; inp.autocomplete = 'off';
    const inc = el('button', 'step-btn', '+'); inc.type = 'button'; inc.setAttribute('aria-label', 'Increase');

    let cur = Number(val);
    const sync = () => {
      inp.value = String(cur);
      dec.disabled = cur <= min;
      inc.disabled = cur >= max;
    };
    const apply = (next) => {
      if (Number.isFinite(next)) cur = Math.max(min, Math.min(max, Math.round(next)));
      sync(); // non-numeric input falls back to the last good value
      onChange(cur);
      renderSettingsDiff();
    };
    const typed = () => (inp.value.trim() === '' ? NaN : Number(inp.value.replace(/,/g, '')));
    dec.addEventListener('click', () => apply(cur - step));
    inc.addEventListener('click', () => apply(cur + step));
    inp.addEventListener('change', () => apply(typed()));
    inp.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
      e.preventDefault();
      const from = Number.isFinite(typed()) ? typed() : cur;
      apply(from + (e.key === 'ArrowUp' ? step : -step));
    });
    sync();

    wrap.append(dec, inp);
    if (unit) wrap.append(el('span', 'step-unit', unit));
    wrap.append(inc);
    return wrap;
  }

  function makeToggle(val, onChange) {
    let on = !!val;
    const t = el('button', 'tact-toggle');
    t.type = 'button';
    t.setAttribute('role', 'switch');
    const sync = () => { t.classList.toggle('on', on); t.setAttribute('aria-checked', String(on)); };
    t.addEventListener('click', () => { on = !on; sync(); onChange(on); renderSettingsDiff(); });
    sync();
    return t;
  }

  // Name the focusable part of a control for assistive tech.
  function labelControl(control, label) {
    const target = control.matches('button, input') ? control : control.querySelector('input, .cselect-trigger');
    if (target) target.setAttribute('aria-label', label);
    return control;
  }

  // "Label (`toml.key`)" renders as a label plus a quiet key, never as literal backticks.
  function appendKeyedLabel(host, text) {
    const m = /^(.*?)\s*\(`([^`]+)`\)$/.exec(text);
    host.appendChild(document.createTextNode(m ? m[1] : text));
    if (m) host.appendChild(el('span', 'cfg-key', m[2]));
    return host;
  }
  const makeGroupTitle = (text) => appendKeyedLabel(el('div', 'cfg-group-title'), text);

  function makeRow(label, desc, control) {
    const row = el('div', 'cfg-row');
    const info = el('div', 'cfg-row-info');
    const descEl = el('span', 'cfg-desc');
    appendInlineMd(descEl, desc);
    info.append(appendKeyedLabel(el('span', 'cfg-label'), label), descEl);
    row.append(info, labelControl(control, label.replace(/\s*\(`.*$/, '')));
    return row;
  }

  const COMMON_ZONES = [
    'Africa/Cairo', 'Africa/Johannesburg', 'Africa/Lagos', 'America/Anchorage', 'America/Chicago', 'America/Denver',
    'America/Halifax', 'America/Los_Angeles', 'America/Mexico_City', 'America/New_York', 'America/Phoenix',
    'America/Sao_Paulo', 'America/Toronto', 'America/Vancouver', 'Asia/Dubai', 'Asia/Hong_Kong', 'Asia/Jakarta',
    'Asia/Kolkata', 'Asia/Seoul', 'Asia/Shanghai', 'Asia/Singapore', 'Asia/Tokyo', 'Australia/Perth',
    'Australia/Sydney', 'Europe/Amsterdam', 'Europe/Berlin', 'Europe/Istanbul', 'Europe/London', 'Europe/Madrid',
    'Europe/Moscow', 'Europe/Paris', 'Europe/Rome', 'Europe/Stockholm', 'Pacific/Auckland', 'Pacific/Honolulu',
  ];

  function timezoneOptions(current) {
    const system = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
    let zones = COMMON_ZONES;
    try { zones = Intl.supportedValuesOf('timeZone'); } catch (_) { /* older WebKit */ }
    const rest = [...new Set([current, 'UTC', ...zones])].filter((z) => z && z !== system);
    return [{ value: system, label: system, sub: 'SYSTEM' }, ...rest.map((z) => ({ value: z, label: z }))];
  }

  function defaultLineageOptions(current) {
    const lineages = ((state.overview && state.overview.lineages) || []).map((l) => l.agent_id);
    const sleepIds = ((state.configDraft && state.configDraft.sleep_agents) || []).map((sa) => sa.agent_id);
    const aliasTargets = ((state.configDraft && state.configDraft.aliases) || []).map(([, v]) => v);
    const avatarIds = ((state.configDraft && state.configDraft.avatars) || []).map(([k]) => k);
    const ids = uniqueValues([current, ...lineages, ...sleepIds, ...aliasTargets, ...avatarIds, ...Object.keys(state.agentIdentities)])
      .map((id) => String(id || '').trim())
      .filter((id) => id && !NON_AGENTS.has(id.toLowerCase()));
    return ids.map((id) => {
      const ident = agentIdentityFor(id);
      const disp = displayNameFor(id);
      const subParts = [];
      if (!sameAgent(disp, id)) subParts.push(id);
      if (ident && ident.harness) subParts.push(ident.harness);
      return { value: id, label: disp.toUpperCase(), sub: subParts.join(' · '), agentId: id };
    });
  }

  function fmtGb(mb) {
    if (mb === null || mb === undefined) return '—';
    return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb} MB`;
  }

  async function loadEmbedderCatalog(force = false) {
    if (state.embedderLoading) return;
    if (state.embedderCatalog && !force) return;
    state.embedderLoading = true;
    try {
      state.embedderCatalog = await invoke('get_embedder_catalog');
    } catch (err) {
      reportFault('HARDWARE PROBE FAILED')(err);
    } finally {
      state.embedderLoading = false;
      if (state.view === 'settings' && state.settingsSection === 'watcher') renderSettingsPanel();
    }
  }

  async function downloadEmbedderModel(model) {
    if (state.embedderDownloading) return;
    if (!state.embedderCatalog || !state.embedderCatalog.kiroku_bin) {
      await copyText(model.init_command, `Copied: ${model.init_command}`);
      return;
    }
    state.embedderConfirm = null;
    state.embedderDownloading = model.preset;
    state.embedderDownloadProgress = {
      preset: model.preset,
      downloaded_bytes: 0,
      total_bytes: (model.approx_disk_mb || 1) * 1024 * 1024,
      percent: 0,
      speed_bps: 0,
      eta_secs: null,
      phase: 'downloading',
    };
    setLocalIndexing(`LOADING ${shortEmbedderModel(model.model_id)}`, true);
    renderSettingsPanel();
    showToast(`Downloading ${model.model_id} (~${model.approx_disk_mb} MB)…`);
    try {
      const res = await invoke('download_embedder_model', { preset: model.preset });
      state.embedderCatalog = await invoke('get_embedder_catalog');
      showToast(res.summary, !res.installed);
    } catch (err) {
      reportFault('MODEL DOWNLOAD FAILED')(err);
    } finally {
      setLocalIndexing(null);
      state.embedderDownloading = null;
      state.embedderDownloadProgress = null;
      if (state.view === 'settings') { renderSettingsPanel(); renderSettingsDiff(); }
    }
  }

  async function uninstallEmbedderModel(model) {
    if (state.embedderDownloading || state.embedderUninstalling) return;
    state.embedderConfirm = null;
    state.embedderUninstalling = model.preset;
    renderSettingsPanel();
    try {
      const res = await invoke('uninstall_embedder_model', { preset: model.preset });
      state.embedderCatalog = await invoke('get_embedder_catalog');
      showToast(res.summary, !res.ok);
    } catch (err) {
      reportFault('MODEL UNINSTALL FAILED')(err);
    } finally {
      state.embedderUninstalling = null;
      if (state.view === 'settings') { renderSettingsPanel(); renderSettingsDiff(); }
    }
  }

  function embedderSelectOptions(d, cat) {
    const models = (cat && cat.models) || [];
    const installedBuiltins = models.filter((m) => m.installed);
    const opts = installedBuiltins.map((m) => {
      const mb = m.disk_bytes > 0 ? `${Math.round(m.disk_bytes / (1024 * 1024))} MB` : `${m.approx_disk_mb || '?'} MB`;
      const tags = [m.preset.toUpperCase(), `${m.dims}D`];
      if (m.recommended_en) tags.push('REC');
      else if (m.recommended_cjk) tags.push('CJK');
      tags.push(mb);
      return {
        value: `onnx:${m.model_id}`,
        label: m.model_id,
        sub: tags.join(' · '),
        color: token('emerald'),
      };
    });

    const customs = (cat && cat.custom_models) || [];
    customs.forEach((c) => {
      const mb = c.disk_bytes > 0 ? `${Math.max(1, Math.round(c.disk_bytes / (1024 * 1024)))} MB` : '';
      const tags = ['CUSTOM'];
      if (c.dims_hint) tags.push(`${c.dims_hint}D`);
      if (mb) tags.push(mb);
      opts.push({
        value: `onnx:${c.id}`,
        label: c.id,
        sub: tags.join(' · '),
        title: `${c.path} (${c.onnx_file})`,
        color: token('cyan'),
      });
    });

    if (
      (d.embedder_backend || 'onnx').toLowerCase() === 'onnx'
      && d.embedder_model
      && !opts.some((o) => o.value.toLowerCase() === `onnx:${d.embedder_model.toLowerCase()}`)
    ) {
      const stockMatch = models.find((m) => m.model_id.toLowerCase() === d.embedder_model.toLowerCase());
      opts.unshift({
        value: `onnx:${d.embedder_model}`,
        label: d.embedder_model,
        sub: stockMatch ? 'NOT DOWNLOADED' : 'CONFIGURED CUSTOM',
        color: stockMatch ? token('amber') : token('cyan'),
      });
    }
    opts.push(
      { value: 'http:', label: 'HTTP / OpenAI-Compatible Endpoint', sub: 'LOCAL GPU / REMOTE', color: token('amber') },
      { value: 'none:', label: 'FTS5 Only (No Embeddings)', sub: '0 MB RAM · LEXICAL', color: token('text-muted') }
    );
    return opts;
  }

  function currentEmbedderChoice(d) {
    const b = (d.embedder_backend || 'onnx').toLowerCase();
    if (b === 'http' || b === 'openai') return 'http:';
    if (b === 'none' || b === 'disabled') return 'none:';
    return `onnx:${d.embedder_model || 'BAAI/bge-base-en-v1.5'}`;
  }

  const MULTI_DEVICE_EPS = new Set(['cuda', 'tensorrt', 'rocm', 'migraphx', 'directml', 'qnn', 'webgpu']);

  function renderExecutionProviderControls(d, g2, cat) {
    if ((d.embedder_backend || 'onnx').toLowerCase() !== 'onnx') return;
    const epCat = cat && cat.execution_providers;
    const providers = (epCat && Array.isArray(epCat.providers) && epCat.providers.length)
      ? epCat.providers
      : [{
          id: 'cpu',
          label: 'CPU (Default — Portable INT8)',
          ort_name: 'CPUExecutionProvider',
          accelerator_kind: 'cpu',
          hardware_detected: true,
          compiled_in_ort: true,
          selectable: true,
          install_hint: 'Always available in every ONNX Runtime build.',
        }];

    const curEp = (d.embedder_execution_provider || (epCat && epCat.configured) || 'cpu').toLowerCase();
    const opts = providers.map((p) => {
      const isDisabled = !p.selectable;
      let sub = '';
      if (p.id === 'auto' && epCat && epCat.auto_resolved) {
        sub = `→ ${epCat.auto_resolved.toUpperCase()}`;
      } else if (!p.selectable && p.hardware_detected && !p.compiled_in_ort) {
        sub = 'NOT IN RUNTIME';
      } else if (!p.selectable) {
        sub = 'UNAVAILABLE';
      } else if (p.id !== 'cpu') {
        sub = String(p.accelerator_kind || 'HW').replace('_', '+').toUpperCase();
      }
      return {
        value: p.id,
        label: p.label || p.id.toUpperCase(),
        sub,
        disabled: isDisabled,
        title: p.install_hint || '',
        color: !p.selectable
          ? token('text-muted')
          : p.id === 'cpu'
            ? token('emerald')
            : token('cyan'),
      };
    });

    if (!opts.some((o) => o.value === curEp)) {
      opts.unshift({
        value: curEp,
        label: `${curEp.toUpperCase()} (configured)`,
        sub: 'CUSTOM',
        color: token('amber'),
      });
    }

    const selEp = makeSelect(
      opts,
      curEp,
      (nextEp) => {
        d.embedder_execution_provider = nextEp;
        if (!MULTI_DEVICE_EPS.has(nextEp)) d.embedder_device_id = 0;
        renderSettingsPanel();
        renderSettingsDiff();
      },
      { searchable: false }
    );

    const epWrap = el('div', 'ep-ctrl-wrap');
    // Only render the status pill when it conveys non-redundant info (active fallback or AUTO target).
    const activeRaw = epCat && epCat.active ? String(epCat.active) : '';
    const isFallback = /fallback/i.test(activeRaw);
    const activeDiffers = Boolean(activeRaw) && activeRaw.toLowerCase() !== curEp;
    let statusText = '';
    if (isFallback || activeDiffers) {
      statusText = activeRaw.toUpperCase();
    } else if (curEp === 'auto' && epCat && epCat.auto_resolved) {
      statusText = `→ ${epCat.auto_resolved.toUpperCase()}`;
    }
    if (statusText) {
      const statusPill = el('span', 'ep-status-pill' + (isFallback ? ' fallback' : ''), statusText);
      if (epCat && Array.isArray(epCat.ort_available_providers) && epCat.ort_available_providers.length) {
        statusPill.title = `Compiled ONNX Runtime providers: ${epCat.ort_available_providers.join(', ')}`;
      }
      epWrap.appendChild(statusPill);
    }
    epWrap.appendChild(selEp);

    const selectedMeta = providers.find((p) => p.id === curEp);
    let epDesc = 'ONNX Runtime hardware accelerator (reloads daemon on save).';
    if (selectedMeta && (!selectedMeta.selectable || selectedMeta.id !== 'cpu') && selectedMeta.install_hint) {
      epDesc = selectedMeta.install_hint;
    }
    g2.appendChild(makeRow('Execution Provider (`embedder.execution_provider`)', epDesc, epWrap));

    if (MULTI_DEVICE_EPS.has(curEp)) {
      g2.appendChild(makeRow(
        'Accelerator Device ID (`embedder.device_id`)',
        `Multi-GPU/NPU ordinal for ${curEp.toUpperCase()} (0 = primary device).`,
        makeStepper(Number(d.embedder_device_id || 0), { min: 0, max: 64, step: 1 }, (v) => { d.embedder_device_id = v; })
      ));
    }
  }

  function renderEmbedderSection(d, g2) {
    const cat = state.embedderCatalog;
    if (!cat && !state.embedderLoading) loadEmbedderCatalog();

    const selM = makeSelect(
      embedderSelectOptions(d, cat),
      currentEmbedderChoice(d),
      (nextVal) => {
        if (nextVal === 'http:') {
          d.embedder_backend = 'http';
        } else if (nextVal === 'none:') {
          d.embedder_backend = 'none';
        } else if (nextVal.startsWith('onnx:')) {
          d.embedder_backend = 'onnx';
          d.embedder_model = nextVal.slice(5);
        }
        renderSettingsPanel();
        renderSettingsDiff();
      },
      { searchable: false }
    );
    g2.appendChild(makeRow(
      'Active Embedding Model (`embedder.model`)',
      `${(d.embedder_backend || 'onnx').toUpperCase()} backend · switching models requires re-embedding existing turns.`,
      selM
    ));
    renderExecutionProviderControls(d, g2, cat);

    if (cat) {
      const hw = cat.hardware;
      const hwTip = [
        hw.total_ram_mb ? `RAM ${fmtGb(hw.total_ram_mb)}` : null,
        hw.available_ram_mb !== null ? `Free ${fmtGb(hw.available_ram_mb)}` : null,
        (hw.local_llm_processes || []).length ? `Local LLM: ${hw.local_llm_processes.join(', ')}` : null,
        cat.rationale ? cat.rationale.replace(/`/g, '') : null,
      ].filter(Boolean).join(' · ');

      const list = el('div', 'embed-model-list');
      cat.models.forEach((m) => {
        const isSelected = (d.embedder_backend || 'onnx').toLowerCase() === 'onnx'
          && (d.embedder_model || '').toLowerCase() === m.model_id.toLowerCase();
        const isBusy = state.embedderDownloading === m.preset;
        const row = el('div', 'embed-model-row' + (isSelected ? ' selected' : ''));

        const info = el('div', 'embed-model-info');
        const head = el('div', 'embed-model-head');
        head.append(
          el('span', 'embed-preset', m.preset.toUpperCase()),
          el('span', 'mono-strong', m.model_id)
        );
        if (m.recommended_en) {
          const tag = el('span', 'embed-tag rec', 'RECOMMENDED');
          tag.title = hwTip;
          head.appendChild(tag);
        } else if (m.recommended_cjk) {
          const tag = el('span', 'embed-tag cjk', 'CJK REC');
          tag.title = hwTip;
          head.appendChild(tag);
        }
        if (!m.feasible) {
          const tag = el('span', 'embed-tag warn', 'TIGHT RAM');
          tag.title = hwTip;
          head.appendChild(tag);
        }

        const specs = el('div', 'embed-model-meta',
          `${m.dims}D${m.native_dims !== m.dims ? ` (MRL/${m.native_dims}D)` : ''} · ${m.approx_disk_mb} MB disk · ~${m.approx_daemon_rss_mb} MB RAM · ${m.license}`
        );
        const sum = el('div', 'cfg-desc', m.summary);
        info.append(head, specs, sum);

        const act = el('div', 'embed-model-actions');
        const cfm = state.embedderConfirm && state.embedderConfirm.preset === m.preset
          ? state.embedderConfirm.kind
          : null;
        if (m.installed) {
          if (cfm === 'uninstall' && !isSelected) {
            const mb = m.disk_bytes > 0 ? ` ${Math.max(1, Math.round(m.disk_bytes / (1024 * 1024)))} MB` : '';
            act.appendChild(el('span', 'embed-confirm-lbl danger', `REMOVE${mb}?`));
            const btnNo = el('button', 'mini-btn embed-act-pill', 'CANCEL');
            btnNo.type = 'button';
            btnNo.addEventListener('click', () => { state.embedderConfirm = null; renderSettingsPanel(); });
            const btnYes = el('button', 'mini-btn danger-solid embed-act-pill', 'UNINSTALL');
            btnYes.type = 'button';
            btnYes.addEventListener('click', () => uninstallEmbedderModel(m));
            act.append(btnNo, btnYes);
          } else {
            act.appendChild(el('span', 'embed-installed', 'INSTALLED'));
            if (isSelected) {
              act.appendChild(el('span', 'wired-pill embed-act-pill', 'ACTIVE'));
            } else {
              const isRemoving = state.embedderUninstalling === m.preset;
              const btnDel = el('button', 'mini-btn danger embed-act-pill');
              btnDel.type = 'button';
              btnDel.disabled = Boolean(state.embedderDownloading || state.embedderUninstalling);
              if (isRemoving) {
                btnDel.textContent = 'REMOVING…';
              } else {
                btnDel.append(el('span', 'embed-uninstall-x', '×'), el('span', '', 'UNINSTALL'));
              }
              btnDel.addEventListener('click', () => {
                state.embedderConfirm = { kind: 'uninstall', preset: m.preset };
                renderSettingsPanel();
              });
              act.appendChild(btnDel);
            }
          }
        } else if (isBusy) {
          const prog = state.embedderDownloadProgress && state.embedderDownloadProgress.preset === m.preset
            ? state.embedderDownloadProgress
            : null;
          const pct = prog ? Math.max(0, Math.min(100, Number(prog.percent || 0))) : 0;
          const dlMb = prog ? (Number(prog.downloaded_bytes || 0) / (1024 * 1024)) : 0;
          const totMb = prog && prog.total_bytes ? (Number(prog.total_bytes) / (1024 * 1024)) : (m.approx_disk_mb || 0);
          const bps = prog ? Number(prog.speed_bps || 0) : 0;
          const speedTxt = bps >= 1024 * 1024
            ? `${(bps / (1024 * 1024)).toFixed(1)} MB/s`
            : bps >= 1024
              ? `${Math.round(bps / 1024)} KB/s`
              : '';
          const etaTxt = prog && prog.eta_secs !== null && prog.eta_secs !== undefined
            ? `ETA ${fmtDurShort(prog.eta_secs)}`
            : '';
          const leftTxt = prog && prog.phase === 'verifying'
            ? 'VERIFYING SHA-256…'
            : `${pct.toFixed(0)}% · ${Math.round(dlMb)} / ${Math.round(totMb)} MB`;
          const rightTxt = prog && prog.phase === 'verifying'
            ? ''
            : [speedTxt, etaTxt].filter(Boolean).join(' · ') || 'CONNECTING…';
          const box = el('div', 'embed-dl-progress');
          box.dataset.dlPreset = m.preset;
          box.dataset.dlDiskMb = String(m.approx_disk_mb || 0);
          const top = el('div', 'embed-dl-top');
          top.append(el('span', 'embed-dl-pct', leftTxt), el('span', 'embed-dl-meta', rightTxt));
          const track = el('div', 'embed-dl-track');
          const fill = el('div', 'embed-dl-fill');
          fill.style.width = `${Math.max(4, pct).toFixed(1)}%`;
          track.appendChild(fill);
          box.append(top, track);
          act.appendChild(box);
        } else if (cfm === 'download' && cat.kiroku_bin) {
          act.appendChild(el('span', 'embed-confirm-lbl', `INSTALL ${m.approx_disk_mb} MB?`));
          const btnNo = el('button', 'mini-btn embed-act-pill', 'CANCEL');
          btnNo.type = 'button';
          btnNo.addEventListener('click', () => { state.embedderConfirm = null; renderSettingsPanel(); });
          const btnYes = el('button', 'mini-btn accent embed-act-pill', 'CONFIRM');
          btnYes.type = 'button';
          btnYes.addEventListener('click', () => downloadEmbedderModel(m));
          act.append(btnNo, btnYes);
        } else {
          const btnDl = el('button', 'mini-btn embed-act-pill' + (m.recommended_en ? ' accent' : ''));
          btnDl.type = 'button';
          btnDl.disabled = Boolean(state.embedderDownloading || state.embedderUninstalling);
          if (cat.kiroku_bin) {
            const ico = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
            ico.setAttribute('viewBox', '0 0 16 16');
            ico.setAttribute('class', 'embed-dl-ico');
            ico.setAttribute('fill', 'none');
            ico.setAttribute('stroke', 'currentColor');
            ico.setAttribute('stroke-width', '2');
            ico.setAttribute('stroke-linecap', 'square');
            ico.innerHTML = '<path d="M8 2v8M4.5 7.5 8 11l3.5-3.5M3 13.5h10"/>';
            btnDl.append(ico, el('span', '', `DOWNLOAD (${m.approx_disk_mb} MB)`));
            btnDl.addEventListener('click', () => {
              state.embedderConfirm = { kind: 'download', preset: m.preset };
              renderSettingsPanel();
            });
          } else {
            btnDl.textContent = `COPY CMD (${m.approx_disk_mb} MB)`;
            btnDl.addEventListener('click', () => downloadEmbedderModel(m));
          }
          act.appendChild(btnDl);
        }

        row.append(info, act);
        list.appendChild(row);
      });
      g2.appendChild(list);
    } else {
      g2.appendChild(el('div', 'mono-dim', state.embedderLoading ? 'Loading ONNX model catalog…' : 'Model catalog unavailable.'));
    }
  }

  const STOCK_HERMES_SOURCES = ['local', 'cli', 'tui', 'webui', 'photon', 'cron', 'oneshot', 'telegram', 'bot_room', '*'];

  function makeTextInput(val, placeholder, onChange, { optional = false, wide = false } = {}) {
    const inp = el('input', 'tact-input' + (wide ? ' wide' : ''));
    inp.type = 'text';
    inp.autocomplete = 'off';
    inp.spellcheck = false;
    inp.placeholder = placeholder || '';
    inp.value = val || '';
    inp.addEventListener('input', () => {
      const v = inp.value;
      onChange(optional ? (v.trim() ? v : null) : v);
      renderSettingsDiff();
    });
    return inp;
  }

  function makeOptNumInput(val, { placeholder = 'auto', min = 0, max = 100000, isFloat = false, unit = '' } = {}, onChange) {
    const wrap = el('div', 'opt-num-wrap');
    const inp = el('input', 'tact-input opt-num-input');
    inp.type = 'text';
    inp.inputMode = isFloat ? 'decimal' : 'numeric';
    inp.autocomplete = 'off';
    inp.placeholder = placeholder;
    inp.value = val === null || val === undefined ? '' : String(val);
    inp.addEventListener('change', () => {
      const raw = inp.value.trim();
      if (!raw) {
        onChange(null);
        renderSettingsDiff();
        return;
      }
      const parsed = Number(raw);
      if (!Number.isFinite(parsed)) {
        inp.value = val === null || val === undefined ? '' : String(val);
        return;
      }
      const clamped = Math.max(min, Math.min(max, isFloat ? Math.round(parsed * 1000) / 1000 : Math.round(parsed)));
      inp.value = String(clamped);
      onChange(clamped);
      renderSettingsDiff();
    });
    wrap.appendChild(inp);
    if (unit) wrap.appendChild(el('span', 'step-unit', unit));
    return wrap;
  }

  function makeFloatStepper(val, { min = 0, max = 1, step = 0.05, unit = '' }, onChange) {
    const wrap = el('div', 'tact-stepper');
    const dec = el('button', 'step-btn', '−'); dec.type = 'button'; dec.setAttribute('aria-label', 'Decrease');
    const inp = el('input', 'step-input'); inp.type = 'text'; inp.inputMode = 'decimal'; inp.autocomplete = 'off';
    const inc = el('button', 'step-btn', '+'); inc.type = 'button'; inc.setAttribute('aria-label', 'Increase');

    let cur = Number(val);
    const round = (n) => Math.round(n * 100) / 100;
    const sync = () => {
      inp.value = cur.toFixed(step < 1 ? 2 : 0);
      dec.disabled = cur <= min;
      inc.disabled = cur >= max;
    };
    const apply = (next) => {
      if (Number.isFinite(next)) cur = round(Math.max(min, Math.min(max, next)));
      sync();
      onChange(cur);
      renderSettingsDiff();
    };
    dec.addEventListener('click', () => apply(cur - step));
    inc.addEventListener('click', () => apply(cur + step));
    inp.addEventListener('change', () => apply(Number(inp.value.trim())));
    sync();

    wrap.append(dec, inp);
    if (unit) wrap.appendChild(el('span', 'step-unit', unit));
    wrap.appendChild(inc);
    return wrap;
  }

  function makePathListEditor(items, { placeholder, emptyText, statusFor }, onChange) {
    const box = el('div', 'path-list-editor');
    const list = [...(items || [])];
    const render = () => {
      clear(box);
      if (!list.length && emptyText) {
        const em = el('div', 'mono-dim');
        appendInlineMd(em, emptyText);
        box.appendChild(em);
      }
      list.forEach((p, idx) => {
        const row = el('div', 'drive-row');
        const left = appendBreakable(el('span'), p);
        const right = el('div', 'drive-row-actions');
        const st = statusFor ? statusFor(p) : null;
        if (st) right.appendChild(el('span', st.cls, st.label));
        const rm = el('button', 'mini-btn danger drive-rm-btn');
        rm.type = 'button';
        rm.appendChild(el('span', 'embed-uninstall-x', '×'));
        rm.setAttribute('aria-label', `Remove ${p}`);
        rm.addEventListener('click', () => {
          list.splice(idx, 1);
          onChange([...list]);
          render();
          renderSettingsDiff();
        });
        right.appendChild(rm);
        row.append(left, right);
        box.appendChild(row);
      });
      const addRow = el('div', 'inline-add-row');
      const inp = el('input', 'tact-input');
      inp.type = 'text';
      inp.autocomplete = 'off';
      inp.spellcheck = false;
      inp.placeholder = placeholder || '/path/to/directory';
      const btn = el('button', 'mini-btn', '+ ADD');
      btn.type = 'button';
      const commit = () => {
        const next = inp.value.trim();
        if (!next || list.includes(next)) { inp.value = ''; return; }
        list.push(next);
        onChange([...list]);
        render();
        renderSettingsDiff();
      };
      btn.addEventListener('click', commit);
      inp.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); commit(); } });
      addRow.append(inp, btn);
      box.appendChild(addRow);
    };
    render();
    return box;
  }

  function setPairEntry(pairs, key, value) {
    const next = (pairs || []).filter(([k]) => k !== key);
    if (value !== null && value !== undefined && String(value).trim() !== '') {
      next.push([key, String(value).trim()]);
    }
    next.sort((a, b) => a[0].localeCompare(b[0]));
    return next;
  }

  function renderLineageRegistry(d) {
    const box = el('div', 'cfg-group');
    const head = makeGroupTitle('LINEAGE DEFINITIONS, MODEL ALIASES & AVATARS (`[aliases], [avatars]`)');
    head.classList.add('with-action');
    const btnNew = el('button', 'mini-btn', state.lineageCreatorOpen ? 'CLOSE' : '+ NEW LINEAGE');
    btnNew.type = 'button';
    btnNew.addEventListener('click', () => {
      state.lineageCreatorOpen = !state.lineageCreatorOpen;
      renderSettingsPanel();
    });
    head.appendChild(btnNew);
    box.appendChild(head);

    if (state.lineageCreatorOpen) {
      const form = el('div', 'lineage-creator');
      const idInp = el('input', 'tact-input');
      idInp.placeholder = 'lineage id (e.g. helium, aria)';
      idInp.autocomplete = 'off';
      const aliasInp = el('input', 'tact-input');
      aliasInp.placeholder = 'model aliases, comma-separated (e.g. gemini-4-helium, helium-chan)';
      aliasInp.autocomplete = 'off';
      const btnCreate = el('button', 'mini-btn accent', 'CREATE LINEAGE');
      btnCreate.type = 'button';
      const create = () => {
        const slug = idInp.value.trim().toLowerCase().replace(/[^a-z0-9_-]+/g, '-').replace(/^[-_]+|[-_]+$/g, '');
        if (!slug || NON_AGENTS.has(slug)) { showToast('Enter a valid lineage slug (a-z, 0-9, -, _).', true); return; }
        let nextAliases = setPairEntry(d.aliases, slug, slug);
        aliasInp.value.split(',').map((s) => s.trim()).filter(Boolean).forEach((al) => {
          nextAliases = setPairEntry(nextAliases, al.toLowerCase(), slug);
        });
        d.aliases = nextAliases;
        state.lineageCreatorOpen = false;
        renderSettingsPanel();
        renderSettingsDiff();
        showToast(`Staged lineage "${slug}" — choose an avatar on its card below.`);
      };
      btnCreate.addEventListener('click', create);
      [idInp, aliasInp].forEach((n) => n.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') { e.preventDefault(); create(); }
      }));
      form.append(idInp, aliasInp, btnCreate);
      box.appendChild(form);
    }

    // Union ALL known lineages across [aliases], [avatars], live chronicle roster, identities,
    // default fallback, and [[sleep.agents]] so lineages using built-in inference are never hidden!
    const byTarget = new Map();
    const ensure = (id) => {
      const k = String(id || '').trim().toLowerCase();
      if (!k || NON_AGENTS.has(k) || k === 'default') return null;
      if (!byTarget.has(k)) byTarget.set(k, { id: k, aliases: [], avatar: '', episodes: 0 });
      return byTarget.get(k);
    };
    (d.aliases || []).forEach(([k, v]) => {
      const e = ensure(v);
      if (e && k) e.aliases.push(k);
    });
    (d.avatars || []).forEach(([k, v]) => {
      const e = ensure(k);
      if (e) e.avatar = v;
    });
    ((state.overview && state.overview.lineages) || []).forEach((l) => {
      const e = ensure(l.agent_id);
      if (e) e.episodes = l.episodes || 0;
    });
    Object.keys(state.agentIdentities || {}).forEach((id) => ensure(id));
    if (d.default_agent_id) ensure(d.default_agent_id);
    (d.sleep_agents || []).forEach((sa) => ensure(sa.agent_id));
    const cards = [...byTarget.values()].sort((a, b) => (b.episodes - a.episodes) || a.id.localeCompare(b.id));

    const listHost = el('div', 'lineage-reg-list');
    const renderCards = () => {
      clear(listHost);
      const q = (state.lineageFilter || '').trim().toLowerCase();
      const visible = q ? cards.filter((c) => c.id.includes(q) || c.aliases.some((a) => a.toLowerCase().includes(q))) : cards;

      if (!visible.length) {
        listHost.appendChild(el('div', 'mono-dim', cards.length ? 'No lineage matches that filter.' : 'No lineages yet. Click + NEW LINEAGE to define one.'));
        return;
      }

      visible.forEach((entry) => {
        const card = el('div', 'lineage-reg-card');
        card.style.borderLeft = `3px solid ${colorFor(entry.id)}`;

        const top = el('div', 'lineage-reg-head');
        const idWrap = el('div', 'lbar-ident');
        const entryDisp = displayNameFor(entry.id);
        const name = el('span', 'mono-strong', entryDisp.toUpperCase());
        name.style.color = colorFor(entry.id);
        idWrap.append(makeAgentAvatar(entry.id, { size: 24 }), name);
        if (!sameAgent(entryDisp, entry.id)) {
          idWrap.appendChild(el('span', 'mono-dim', entry.id));
        }
        if (d.default_agent_id && d.default_agent_id.toLowerCase() === entry.id) {
          idWrap.appendChild(el('span', 'link-pill', 'DEFAULT'));
        }
        const hasOverrides = entry.aliases.length > 0 || Boolean(entry.avatar);
        if (!hasOverrides) {
          idWrap.appendChild(el('span', 'mono-dim', 'BUILT-IN INFERENCE'));
        }
        top.appendChild(idWrap);
        if (hasOverrides) {
          const btnRm = el('button', 'mini-btn danger', entry.episodes > 0 ? 'CLEAR OVERRIDES' : 'REMOVE');
          btnRm.type = 'button';
          btnRm.setAttribute('aria-label', `Clear ${entry.id} alias and avatar rules`);
          btnRm.addEventListener('click', () => {
            d.aliases = (d.aliases || []).filter(([, v]) => v.toLowerCase() !== entry.id);
            d.avatars = (d.avatars || []).filter(([k]) => k.toLowerCase() !== entry.id);
            renderSettingsPanel();
            renderSettingsDiff();
          });
          top.appendChild(btnRm);
        }

        const aliasRow = el('div', 'lineage-reg-row');
        aliasRow.appendChild(el('span', 'meta-k', 'MODEL / NAME ALIASES'));
        aliasRow.appendChild(labelControl(
          makeTagAutocomplete(
            entry.aliases,
            [],
            `Add alias → ${entry.id}…`,
            (nextList) => {
              let kept = (d.aliases || []).filter(([, v]) => v.toLowerCase() !== entry.id);
              nextList.forEach((al) => { kept = setPairEntry(kept, al.toLowerCase(), entry.id); });
              d.aliases = kept;
            }
          ),
          `Aliases for ${entry.id}`
        ));

        const avRow = el('div', 'lineage-reg-row');
        avRow.appendChild(appendKeyedLabel(el('span', 'meta-k'), 'AVATAR OVERRIDE (`[avatars]`)'));
        const ident = agentIdentityFor(entry.id);
        const hasSavedCustom = Boolean(entry.avatar) || Boolean(ident && ident.avatar_source === 'kiroku_avatars');
        const picker = el('div', 'avatar-picker-row');
        const pLeft = el('div', 'avatar-picker-left');
        pLeft.appendChild(makeAgentAvatar(entry.id, { size: 36 }));
        const pMeta = el('div', 'avatar-picker-meta');
        const sourceLabel = entry.avatar
          ? 'Custom avatar'
          : ident && ident.avatar_source === 'kiroku_avatars'
            ? 'Custom avatar (avatars dir)'
            : ident && (ident.avatar_source === 'hermes_profile' || ident.avatar_source === 'hermes_default')
              ? 'Hermes profile avatar'
              : 'Auto-detected brand icon';
        pMeta.append(el('span', 'avatar-picker-status', sourceLabel));
        if (entry.avatar) {
          pMeta.append(el('span', 'avatar-picker-sub', entry.avatar.split(/[\\/]/).pop()));
        }
        pLeft.appendChild(pMeta);
        const pActs = el('div', 'avatar-picker-actions');
        const btnPick = el('button', 'mini-btn accent', hasSavedCustom ? 'CHANGE IMAGE' : 'CHOOSE IMAGE');
        btnPick.type = 'button';
        btnPick.addEventListener('click', () => openAvatarPicker(entry.id));
        pActs.appendChild(btnPick);
        if (hasSavedCustom) {
          const btnReset = el('button', 'mini-btn danger', 'RESET');
          btnReset.type = 'button';
          btnReset.addEventListener('click', () => resetAgentAvatar(entry.id));
          pActs.appendChild(btnReset);
        }
        picker.addEventListener('dragover', (e) => {
          e.preventDefault();
          picker.classList.add('dragover');
        });
        picker.addEventListener('dragleave', () => picker.classList.remove('dragover'));
        picker.addEventListener('drop', (e) => {
          e.preventDefault();
          picker.classList.remove('dragover');
          const file = e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files[0];
          if (file) loadAvatarFileForCrop(entry.id, file);
        });
        picker.append(pLeft, pActs);
        avRow.appendChild(picker);

        card.append(top, aliasRow, avRow);
        listHost.appendChild(card);
      });
    };

    if (cards.length > 8) {
      const filt = el('input', 'tact-input');
      filt.placeholder = `Filter ${cards.length} lineages…`;
      filt.value = state.lineageFilter;
      filt.addEventListener('input', () => {
        state.lineageFilter = filt.value;
        renderCards();
      });
      box.appendChild(filt);
    }

    renderCards();
    box.appendChild(listHost);
    return box;
  }

  function renderWorkspaceRouting(d) {
    const box = el('div', 'cfg-group');
    box.appendChild(makeGroupTitle('WORKSPACE LINEAGE ROUTING (`[workspace_aliases]`)'));
    const pairs = d.workspace_aliases || [];
    if (!pairs.length) {
      const em = el('div', 'mono-dim');
      appendInlineMd(em, 'Map `<workspace>` or `<workspace>:<lineage>` to a canonical lineage during transcript extraction.');
      box.appendChild(em);
    }
    pairs.forEach(([wsKey, target], idx) => {
      const row = el('div', 'drive-row');
      const left = el('div', 'ws-route-pair');
      left.append(appendBreakable(el('span'), wsKey), el('span', 'mono-dim', '→'), el('span', 'mono-strong', target));
      const rm = el('button', 'mini-btn danger', '×');
      rm.type = 'button';
      rm.setAttribute('aria-label', `Remove workspace alias ${wsKey}`);
      rm.addEventListener('click', () => {
        d.workspace_aliases = d.workspace_aliases.filter((_, i) => i !== idx);
        renderSettingsPanel();
        renderSettingsDiff();
      });
      row.append(left, rm);
      box.appendChild(row);
    });
    const addRow = el('div', 'inline-add-row');
    const keyInp = el('input', 'tact-input');
    keyInp.placeholder = 'workspace or workspace:lineage (e.g. Kiroku:opus)';
    keyInp.autocomplete = 'off';
    const tgtOpts = defaultLineageOptions(d.default_agent_id);
    let tgtVal = (tgtOpts[0] && tgtOpts[0].value) || d.default_agent_id || 'default';
    const tgtSel = makeSelect(tgtOpts, tgtVal, (v) => { tgtVal = v; }, { searchable: true });
    const btnAdd = el('button', 'mini-btn', '+ ROUTE');
    btnAdd.type = 'button';
    const add = () => {
      const k = keyInp.value.trim();
      if (!k || !tgtVal) return;
      d.workspace_aliases = setPairEntry(d.workspace_aliases, k, tgtVal);
      renderSettingsPanel();
      renderSettingsDiff();
    };
    btnAdd.addEventListener('click', add);
    keyInp.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); add(); } });
    addRow.append(keyInp, tgtSel, btnAdd);
    box.appendChild(addRow);
    return box;
  }

  function renderSettingsPanel() {
    closeActiveDropdown();
    const d = state.configDraft;
    if (!d) return;
    const host = $('settings-main');
    clear(host);

    if (d.config_error) {
      const errBanner = el('div', 'rigor-status-banner');
      errBanner.style.borderLeftColor = 'var(--orange)';
      errBanner.append(
        el('div', 'mono-strong', 'CONFIG.TOML PARSE ERROR — DEFAULTS SHOWN (SAVING BLOCKED)'),
        el('div', 'mono-dim', d.config_error)
      );
      host.appendChild(errBanner);
    }

    if (state.settingsSection === 'general') {
      const g1 = el('div', 'cfg-group');
      g1.appendChild(makeGroupTitle('DEFAULTS & USER IDENTITY'));
      g1.appendChild(makeRow(
        'Default Lineage (`defaults.agent_id`)',
        'Fallback identity when KIROKU_AGENT_ID is unset.',
        makeSelect(defaultLineageOptions(d.default_agent_id), d.default_agent_id, (v) => { d.default_agent_id = v; renderSettingsDiff(); }, { searchable: true })
      ));

      g1.appendChild(makeRow(
        'Local Timezone (`defaults.timezone`)',
        'IANA timezone for local_date bucketing & daily chapters.',
        makeSelect(timezoneOptions(d.timezone), d.timezone, (v) => { d.timezone = v; renderSettingsDiff(); }, { searchable: true })
      ));

      const HARNESS_BUDGET_SPECS = {
        antigravity: { def: '8 KiB', max: '10 KiB cliff', cliff: 10240 },
        codex: { def: '8 KiB', max: '10 KiB cliff', cliff: 10240 },
        claude: { def: '16 KiB', max: '48 KiB · 7 KiB hook', cliff: 49152 },
        cursor: { def: '16 KiB', max: '48 KiB', cliff: 49152 },
        opencode: { def: '16 KiB', max: '48 KiB', cliff: 49152 },
        grok: { def: '16 KiB', max: '48 KiB', cliff: 49152 },
        gemini: { def: '16 KiB', max: '48 KiB', cliff: 49152 },
        omp: { def: '16 KiB', max: '48 KiB', cliff: 49152 },
        hermes: { def: 'Auto/profile', max: '48 KiB', cliff: 49152 },
      };

      const briefCtrl = el('div', 'brief-presets');
      [
        [8192, '8K SAFE'],
        [16384, '16K WIDE'],
        [32768, '32K DEEP'],
      ].forEach(([val, lbl]) => {
        const b = el('button', 'mini-btn' + (d.boot_brief_budget_bytes === val ? ' accent' : ''), lbl);
        b.type = 'button';
        b.addEventListener('click', () => {
          d.boot_brief_budget_bytes = val;
          renderSettingsPanel();
          renderSettingsDiff();
        });
        briefCtrl.appendChild(b);
      });
      briefCtrl.appendChild(makeStepper(
        d.boot_brief_budget_bytes,
        { min: 2048, max: 49152, step: 1024, unit: 'B' },
        (v) => { d.boot_brief_budget_bytes = v; renderSettingsPanel(); }
      ));

      g1.appendChild(makeRow(
        'Boot Brief Byte Budget (`boot.brief_budget_bytes`)',
        'Global fallback inline cap (2–48 KiB) when a harness does not pass KIROKU_BRIEF_BUDGET.',
        briefCtrl
      ));

      const detectedHarnesses = ((state.ops && state.ops.harnesses) || []).filter((h) => h.detected && h.kind !== 'orchestrator');
      if (detectedHarnesses.length) {
        const bGrid = el('div', 'brief-harness-grid');
        detectedHarnesses.forEach((h) => {
          const spec = HARNESS_BUDGET_SPECS[h.slug] || { def: '8 KiB', max: '48 KiB', cliff: 49152 };
          const overCliff = d.boot_brief_budget_bytes > spec.cliff;
          const item = el('div', 'brief-harness-item' + (overCliff ? ' warn' : ''));
          const top = el('div', 'brief-harness-top');
          const left = el('div', 'brief-harness-left');
          left.append(makeHarnessBadge(h.slug, 18), el('span', 'mono-strong', h.name));
          const defTag = el('span', 'brief-harness-def', overCliff ? `> ${spec.max}` : `DEFAULT ${spec.def}`);
          top.append(left, defTag);
          const bot = el('div', 'brief-harness-bot');
          bot.append(
            el('span', '', `MAX ${spec.max}`),
            el('span', '', h.wired_brief_budget ? `LIVE ${Math.round(h.wired_brief_budget / 1024)} KiB` : '')
          );
          item.append(top, bot);
          bGrid.appendChild(item);
        });
        g1.appendChild(bGrid);
      }

      g1.appendChild(makeRow(
        'User Subject Aliases (`user.aliases`)',
        'Case-insensitive names referring to the user in facts & profile views.',
        makeTagAutocomplete(d.user_aliases || [], ['user'], 'Add user alias…', (next) => { d.user_aliases = next; })
      ));

      const gSys = el('div', 'cfg-group');
      gSys.appendChild(makeGroupTitle('APPEARANCE, MENU BAR & LOGIN STARTUP'));

      const makeSegPick = (options, activeVal, onSelect) => {
        const box = el('div', 'seg-pick');
        box.setAttribute('role', 'group');
        options.forEach(([val, lbl]) => {
          const btn = el('button', 'seg-pick-btn' + (activeVal === val ? ' active' : ''), lbl);
          btn.type = 'button';
          btn.setAttribute('aria-pressed', String(activeVal === val));
          btn.addEventListener('click', () => onSelect(val));
          box.appendChild(btn);
        });
        return box;
      };

      const themeCtrl = el('div', 'sys-ctrl-wrap');
      themeCtrl.appendChild(makeSegPick(
        [['system', 'SYSTEM'], ['dark', 'DARK'], ['light', 'LIGHT']],
        state.themePref,
        (mode) => setThemePreference(mode)
      ));
      if (state.themePref === 'system') {
        themeCtrl.appendChild(el('span', 'sys-os-pill', `OS · ${state.osAppTheme.toUpperCase()}`));
      }
      gSys.appendChild(makeRow(
        'UI Theme Mode',
        'Sync automatically with OS appearance or lock to Gunmetal Dark / Archival Paper Light.',
        themeCtrl
      ));

      const trayBarDark = state.trayMode === 'dark' || (state.trayMode === 'system' && state.osTrayTheme === 'dark');
      const trayBracketColor = state.trayStyle === 'colored'
        ? (trayBarDark ? '#22d3ee' : '#0284c7')
        : (trayBarDark ? '#f8fafc' : '#0f172a');
      const trayGlyphColor = trayBarDark ? '#f8fafc' : '#0f172a';
      const activeBadge = computeSystemBadge().kind;
      const trayPreview = el('span', `tray-preview-strip ${trayBarDark ? 'dark-bar' : 'light-bar'}`);
      trayPreview.title = `${state.trayStyle} · ${state.trayMode}${state.trayMode === 'system' ? ` (OS ${state.osTrayTheme})` : ''}`;
      const pSvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      pSvg.setAttribute('viewBox', '0 0 24 24');
      pSvg.setAttribute('width', '18');
      pSvg.setAttribute('height', '18');
      const addPath = (dAttr, fill) => {
        const p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
        p.setAttribute('d', dAttr);
        p.setAttribute('fill', fill);
        pSvg.appendChild(p);
      };
      addPath('M2 2h6v2H4v4H2V2zm14 0h6v6h-2V4h-4V2zM2 16h2v4h4v2H2v-6zm18 0h2v6h-6v-2h4v-4z', trayBracketColor);
      const tNode = document.createElementNS('http://www.w3.org/2000/svg', 'text');
      tNode.setAttribute('x', '12');
      tNode.setAttribute('y', '16.5');
      tNode.setAttribute('text-anchor', 'middle');
      tNode.setAttribute('font-size', '12.5');
      tNode.setAttribute('font-weight', '800');
      tNode.setAttribute('fill', trayGlyphColor);
      tNode.textContent = '記';
      pSvg.appendChild(tNode);
      if (activeBadge !== 'none') {
        const dot = document.createElementNS('http://www.w3.org/2000/svg', 'circle');
        dot.setAttribute('cx', '19.5');
        dot.setAttribute('cy', '4.5');
        dot.setAttribute('r', '3.3');
        dot.setAttribute('fill', activeBadge === 'alert' ? '#f97316' : (trayBarDark ? '#22d3ee' : '#0284c7'));
        dot.setAttribute('stroke', trayBarDark ? '#141923' : '#e8ecf2');
        dot.setAttribute('stroke-width', '1.4');
        pSvg.appendChild(dot);
      }
      trayPreview.appendChild(pSvg);

      const trayCtrl = el('div', 'sys-ctrl-wrap');
      trayCtrl.append(
        trayPreview,
        makeSegPick(
          [['monochrome', 'MONOCHROME'], ['colored', 'COLORED']],
          state.trayStyle,
          (style) => setTrayAppearance(style, state.trayMode)
        ),
        makeSegPick(
          [['system', 'SYSTEM'], ['dark', 'DARK'], ['light', 'LIGHT']],
          state.trayMode,
          (mode) => setTrayAppearance(state.trayStyle, mode)
        )
      );
      const barName = state.platform === 'macos' ? 'Menu Bar' : 'System Tray';
      gSys.appendChild(makeRow(
        `${barName} Icon`,
        'Style (monochrome / colored) & contrast target (system / dark bar / light bar); shows status & update dot.',
        trayCtrl
      ));

      const as = state.autostart;
      const appSwitch = makeToggle(Boolean(as && as.app_enabled), (v) => toggleAutostart('app', v));
      if (state.autostartBusy.app) appSwitch.disabled = true;
      gSys.appendChild(makeRow(
        'Automatically Launch Kiroku Chronicle',
        as ? `${as.app_mechanism} · starts desktop companion on OS login.` : 'Starts Kiroku Chronicle automatically when you sign in.',
        appSwitch
      ));

      const daemonSwitch = makeToggle(Boolean(as && as.daemon_enabled), (v) => toggleAutostart('daemon', v));
      if (state.autostartBusy.daemon) daemonSwitch.disabled = true;
      gSys.appendChild(makeRow(
        'Automatically Launch Kiroku Daemon',
        as
          ? `${as.daemon_mechanism} · keeps background watcher, sleep & live socket running on OS login.`
          : 'Starts the Kiroku background server automatically on OS login.',
        daemonSwitch
      ));

      const gUpd = el('div', 'cfg-group');
      gUpd.appendChild(makeGroupTitle('UPDATES & HARNESS SYNC (`[updates]`)'));
      gUpd.appendChild(makeRow('Check GitHub Releases (`updates.check_enabled`)', 'Background release check cached locally; never blocks MCP calls.', makeToggle(d.updates_check_enabled, (v) => { d.updates_check_enabled = v; })));
      gUpd.appendChild(makeRow('Check Interval (`updates.check_interval_hours`)', 'Minimum hours between remote release checks.', makeStepper(d.updates_check_interval_hours, { min: 1, max: 168, step: 1, unit: 'h' }, (v) => { d.updates_check_interval_hours = v; })));
      gUpd.appendChild(makeRow('Auto-Sync Harness Skills & Plugins (`updates.auto_sync_harnesses`)', 'Refreshes stock SKILL.md, Hermes MemoryProvider, and fenced protocol blocks on daemon start.', makeToggle(d.updates_auto_sync_harnesses, (v) => { d.updates_auto_sync_harnesses = v; })));

      host.append(gSys, g1, gUpd);
    } else if (state.settingsSection === 'lineages') {
      host.append(renderLineageRegistry(d), renderWorkspaceRouting(d));
    } else if (state.settingsSection === 'keybinds') {
      host.append(renderKeybindsGroup());
    } else if (state.settingsSection === 'paths') {
      const gHermes = el('div', 'cfg-group');
      gHermes.appendChild(makeGroupTitle('HERMES AGENT INGESTION (`[paths]`)'));
      gHermes.appendChild(makeRow(
        'Named Profiles Allowlist (`paths.hermes_profiles`)',
        'Explicit allowlist of `~/.hermes/profiles/<name>/state.db` profiles to ingest.',
        makeTagAutocomplete(d.paths_hermes_profiles || [], [], 'Add Hermes profile…', (next) => { d.paths_hermes_profiles = next; })
      ));
      gHermes.appendChild(makeRow(
        'Session Sources (`paths.hermes_sources`)',
        'Leave empty for local interactive defaults; `*` ingests all non-sleep sources.',
        makeTagAutocomplete(d.paths_hermes_sources || [], STOCK_HERMES_SOURCES, 'Default interactive sources…', (next) => {
          d.paths_hermes_sources = next.length ? next : null;
        })
      ));
      gHermes.appendChild(makeRow(
        'Default Hermes State DB (`paths.hermes_state_db`)',
        'Override `~/.hermes/state.db` (set `/dev/null` to ingest named profiles only).',
        makeTextInput(d.paths_hermes_state_db, '~/.hermes/state.db', (v) => { d.paths_hermes_state_db = v; }, { optional: true })
      ));

      const gOrch = el('div', 'cfg-group');
      gOrch.appendChild(makeGroupTitle('MULTI-HARNESS ORCHESTRATORS (`T3 CODE`, `HERDR`)'));
      gOrch.appendChild(makeRow(
        'T3 Code Userdata (`paths.t3_userdata_dir`)',
        'Default `~/.t3/userdata` (contains `statev2.sqlite` & managed provider profiles).',
        makeTextInput(d.paths_t3_userdata_dir, '~/.t3/userdata', (v) => { d.paths_t3_userdata_dir = v; }, { optional: true })
      ));
      const subHerdr = el('div', 'cfg-sub-block');
      subHerdr.appendChild(appendKeyedLabel(el('span', 'cfg-label'), 'Herdr & Extra Transcript Dirs (`paths.extra_transcript_dirs`)'));
      subHerdr.appendChild(makePathListEditor(d.paths_extra_transcript_dirs, { placeholder: '~/exported-herdr-logs', emptyText: 'Using auto-detected defaults.' }, (next) => { d.paths_extra_transcript_dirs = next; }));
      gOrch.appendChild(subHerdr);

      const gSingle = el('div', 'cfg-group');
      gSingle.appendChild(makeGroupTitle('DIRECT HARNESS PATH OVERRIDES (`[paths]`)'));
      [
        ['Claude Code Projects (`paths.claude_projects_dir`)', 'Default `~/.claude/projects`.', 'paths_claude_projects_dir', '~/.claude/projects'],
        ['OpenCode SQLite DB (`paths.opencode_db_path`)', 'Override OpenCode `opencode.db` path.', 'paths_opencode_db_path', '~/.local/share/opencode/opencode.db'],
        ['Grok CLI Sessions (`paths.grok_sessions_dir`)', 'Default `~/.grok/sessions`.', 'paths_grok_sessions_dir', '~/.grok/sessions'],
        ['Codex CLI Sessions (`paths.codex_sessions_dir`)', 'Default `~/.codex/sessions`.', 'paths_codex_sessions_dir', '~/.codex/sessions'],
        ['Cursor / Grok Build User Dir (`paths.cursor_dir`)', 'Directory containing `workspaceStorage/`.', 'paths_cursor_dir', '~/Library/Application Support/Cursor/User'],
      ].forEach(([label, desc, field, ph]) => {
        gSingle.appendChild(makeRow(label, desc, makeTextInput(d[field], ph, (v) => { d[field] = v; }, { optional: true })));
      });

      const gMulti = el('div', 'cfg-group');
      gMulti.appendChild(makeGroupTitle('MULTI-DIRECTORY HARNESS ROOTS (`[paths]`)'));
      [
        ['Antigravity Roots (`paths.antigravity_dirs`)', 'paths_antigravity_dirs', '~/.gemini/antigravity'],
        ['Pi / Oh My Pi Dirs (`paths.pi_omp_dirs`)', 'paths_pi_omp_dirs', '~/.omp/agent/sessions'],
      ].forEach(([label, field, ph]) => {
        const sub = el('div', 'cfg-sub-block');
        sub.appendChild(appendKeyedLabel(el('span', 'cfg-label'), label));
        sub.appendChild(makePathListEditor(d[field], { placeholder: ph, emptyText: 'Using auto-detected defaults.' }, (next) => { d[field] = next; }));
        gMulti.appendChild(sub);
      });
      host.append(gOrch, gHermes, gSingle, gMulti);
    } else if (state.settingsSection === 'watcher') {
      const g1 = el('div', 'cfg-group');
      g1.appendChild(makeGroupTitle('BACKGROUND TRANSCRIPT WATCHER (`[watcher]`)'));
      g1.appendChild(makeRow('Watcher Enabled', 'Incrementally indexes active harness transcripts inside the shared daemon.', makeToggle(d.watcher_enabled, (v) => { d.watcher_enabled = v; })));
      g1.appendChild(makeRow(
        'Poll Interval',
        'Minimum 10s. Lower = fresher recall, higher = quieter disk.',
        makeStepper(d.watcher_interval_secs, { min: 10, max: 3600, step: 10, unit: 's' }, (v) => { d.watcher_interval_secs = v; })
      ));
      g1.appendChild(makeRow('Embed New Turns Automatically', 'Computes local ONNX vectors for new raw turns off the request path.', makeToggle(d.watcher_embed_new_turns, (v) => { d.watcher_embed_new_turns = v; })));

      const embedBackend = (d.embedder_backend || 'onnx').toLowerCase();
      const g2 = el('div', 'cfg-group');
      const g2Head = makeGroupTitle('EMBEDDER & MODEL CATALOG (`[embedder]`)');
      if (embedBackend !== 'none') {
        g2Head.classList.add('with-action');
        const btnAdv = el('button', 'mini-btn', state.embedderAdvOpen ? 'HIDE TUNING' : 'ADVANCED TUNING');
        btnAdv.type = 'button';
        btnAdv.addEventListener('click', () => { state.embedderAdvOpen = !state.embedderAdvOpen; renderSettingsPanel(); });
        g2Head.appendChild(btnAdv);
      }
      g2.appendChild(g2Head);
      renderEmbedderSection(d, g2);

      if (embedBackend === 'http') {
        g2.appendChild(makeRow(
          'HTTP Embeddings URL (`embedder.http_url`)',
          d.embedder_http_api_key_set ? 'API key configured (redacted; never shown in UI).' : 'OpenAI-compatible `/v1/embeddings` endpoint.',
          makeTextInput(d.embedder_http_url, 'http://127.0.0.1:11434/v1/embeddings', (v) => { d.embedder_http_url = v; }, { optional: true })
        ));
        g2.appendChild(makeRow(
          'HTTP Model Name (`embedder.model`)',
          'Model string passed in the `/v1/embeddings` request payload.',
          makeTextInput(d.embedder_model, 'nomic-embed-text', (v) => { d.embedder_model = v; })
        ));
      }

      if (state.embedderAdvOpen && embedBackend !== 'none') {
        const activeOnnxModel = embedBackend === 'onnx' && state.embedderCatalog
          ? (state.embedderCatalog.models || []).find((m) => m.model_id.toLowerCase() === (d.embedder_model || '').toLowerCase())
          : null;
        const showDims = embedBackend === 'http'
          || !activeOnnxModel
          || (Array.isArray(activeOnnxModel.mrl_dims) && activeOnnxModel.mrl_dims.length > 1)
          || d.embedder_dims !== null;
        if (showDims) {
          const dimsHint = activeOnnxModel && Array.isArray(activeOnnxModel.mrl_dims) && activeOnnxModel.mrl_dims.length > 1
            ? `Matryoshka override (${activeOnnxModel.mrl_dims.join(' / ')}D supported).`
            : embedBackend === 'http'
              ? 'Optional output vector dimension passed to the HTTP endpoint.'
              : 'Optional output dimension override for custom ONNX models.';
          g2.appendChild(makeRow('Output Dimensions (`embedder.dims`)', dimsHint, makeOptNumInput(d.embedder_dims, { placeholder: 'model default', min: 64, max: 4096, unit: 'D' }, (v) => { d.embedder_dims = v; })));
        }
        g2.appendChild(makeRow('Cosine Similarity Floor (`embedder.min_similarity`)', 'Minimum cosine score (`0.0–1.0`); empty uses model default.', makeOptNumInput(d.embedder_min_similarity, { placeholder: 'auto', min: 0, max: 1, isFloat: true }, (v) => { d.embedder_min_similarity = v; })));
        g2.appendChild(makeRow('Chunk Window (`embedder.chunk_chars`)', 'Max characters per embedded chunk (default `1500`; lower for CJK).', makeOptNumInput(d.embedder_chunk_chars, { placeholder: '1500', min: 200, max: 8192, unit: 'ch' }, (v) => { d.embedder_chunk_chars = v; })));
        g2.appendChild(makeRow('Chunk Overlap (`embedder.chunk_overlap_chars`)', 'Overlap between adjacent chunks (default 15% of window).', makeOptNumInput(d.embedder_chunk_overlap_chars, { placeholder: '15%', min: 0, max: 2048, unit: 'ch' }, (v) => { d.embedder_chunk_overlap_chars = v; })));
        g2.appendChild(makeRow('Query Prefix (`embedder.query_prefix`)', 'Optional retrieval instruction prepended to search queries.', makeTextInput(d.embedder_query_prefix, 'model default', (v) => { d.embedder_query_prefix = v; }, { optional: true })));
        g2.appendChild(makeRow('Document Prefix (`embedder.doc_prefix`)', 'Optional prefix prepended to indexed chunks (e.g. `search_document: `).', makeTextInput(d.embedder_doc_prefix, 'none', (v) => { d.embedder_doc_prefix = v; }, { optional: true })));
        if (embedBackend === 'onnx') {
          g2.appendChild(makeRow(
            'Idle ONNX Unload (`embedder.idle_unload_secs`)',
            'Seconds of embed inactivity before dropping the ONNX session to reclaim idle RAM (`0` keeps it resident; reloads in ~150 ms).',
            makeStepper(Number(d.embedder_idle_unload_secs ?? 300), { min: 0, max: 86400, step: 60, unit: 's' }, (v) => { d.embedder_idle_unload_secs = v; })
          ));
          g2.appendChild(makeRow('Pinned ONNX SHA-256 (`embedder.model_sha256`)', 'Optional hex checksum lock for custom local ONNX models.', makeTextInput(d.embedder_model_sha256, 'built-in catalog pin', (v) => { d.embedder_model_sha256 = v; }, { optional: true })));
          g2.appendChild(makeRow('Pinned ORT SHA-256 (`embedder.ort_sha256`)', 'Optional hex checksum lock for `libonnxruntime`.', makeTextInput(d.embedder_ort_sha256, 'built-in pin', (v) => { d.embedder_ort_sha256 = v; }, { optional: true })));
        }
        const selStorageQ = makeSelect(
          [
            { value: 'auto', label: 'AUTO', sub: 'i8 raw · f16 sem' },
            { value: 'i8', label: 'INT8', sub: '4× compact' },
            { value: 'f16', label: 'FP16', sub: '2× compact' },
            { value: 'f32', label: 'FP32', sub: 'Full float' },
          ],
          d.embedder_storage_quant || 'auto',
          (nextVal) => { d.embedder_storage_quant = nextVal; renderSettingsDiff(); }
        );
        g2.appendChild(makeRow(
          'On-Disk Vector Storage (`embedder.storage_quant`)',
          '`auto` packs raw turns as `i8` (4× smaller) and episodes/chapters/facts as `f16` (2× smaller); existing rows stay readable.',
          selStorageQ
        ));
      }

      const gSearch = el('div', 'cfg-group');
      gSearch.appendChild(makeGroupTitle('SEARCH RANKING & VECTOR CACHE (`[search]`)'));
      const selQ = makeSelect(
        [
          { value: 'auto', label: 'AUTO', sub: 'int8 > 15k' },
          { value: 'f32', label: 'F32', sub: 'Full precision' },
          { value: 'int8', label: 'INT8', sub: '4× compact' },
        ],
        d.vector_cache_quant,
        (nextVal) => { d.vector_cache_quant = nextVal; renderSettingsDiff(); }
      );
      gSearch.appendChild(makeRow('In-RAM Vector Cache Quantization (`search.vector_cache_quant`)', '`auto` switches to 4×-compact int8 above 15,000 chunks.', selQ));
      gSearch.appendChild(makeRow('Recency Boost Weight (`search.recency_weight`)', '`0.00` disables decay. Pinned & self_model episodes are always exempt.', makeFloatStepper(d.recency_weight, { min: 0, max: 1, step: 0.05 }, (v) => { d.recency_weight = v; })));
      gSearch.appendChild(makeRow('Recency Half-Life (`search.recency_half_life_days`)', 'Days for recency boost to halve when weight > 0.', makeStepper(Math.round(d.recency_half_life_days || 45), { min: 1, max: 365, step: 5, unit: 'd' }, (v) => { d.recency_half_life_days = v; })));

      const gRerank = el('div', 'cfg-group');
      gRerank.appendChild(makeGroupTitle('CROSS-ENCODER RERANKER (`[reranker]`)'));
      gRerank.appendChild(makeRow('Reranker Enabled (`reranker.enabled`)', d.reranker_api_key_set ? 'API key configured (redacted).' : 'Re-scores top RRF candidates via `/v1/rerank`; falls back safely on timeout.', makeToggle(d.reranker_enabled, (v) => { d.reranker_enabled = v; })));
      gRerank.appendChild(makeRow('Reranker Endpoint URL (`reranker.url`)', 'Local llama-server `--reranking`, TEI, Infinity, or Jina URL.', makeTextInput(d.reranker_url, 'http://127.0.0.1:8080/v1/rerank', (v) => { d.reranker_url = v; }, { optional: true })));
      gRerank.appendChild(makeRow('Reranker Model (`reranker.model`)', 'Optional model identifier passed in the request payload.', makeTextInput(d.reranker_model, 'bge-reranker-v2-m3', (v) => { d.reranker_model = v; }, { optional: true })));
      gRerank.appendChild(makeRow('RRF Candidates (`reranker.candidates`)', 'How many top RRF results to rerank (default `50`).', makeStepper(d.reranker_candidates || 50, { min: 5, max: 200, step: 5 }, (v) => { d.reranker_candidates = v; })));
      gRerank.appendChild(makeRow('Max Document Chars (`reranker.max_doc_chars`)', 'Per-document character cap sent to reranker (default `1500`).', makeStepper(d.reranker_max_doc_chars || 1500, { min: 256, max: 8192, step: 128, unit: 'ch' }, (v) => { d.reranker_max_doc_chars = v; })));
      gRerank.appendChild(makeRow('Timeout (`reranker.timeout_secs`)', 'Whole-request timeout before falling back to RRF order.', makeStepper(d.reranker_timeout_secs || 20, { min: 2, max: 120, step: 2, unit: 's' }, (v) => { d.reranker_timeout_secs = v; })));

      host.append(g1, g2, gSearch, gRerank);
    } else if (state.settingsSection === 'backup') {
      const makeWarnNote = (lead, body) => {
        const note = el('div', 'cfg-warn-note');
        note.append(el('span', 'cfg-warn-head', lead), document.createTextNode(` · ${body}`));
        return note;
      };
      const makeDisabledRow = (label, desc, control, disabled) => {
        if (disabled) {
          control.disabled = true;
          control.setAttribute('aria-disabled', 'true');
        }
        const row = makeRow(label, desc, control);
        if (disabled) row.classList.add('is-disabled');
        return row;
      };

      const gMd = el('div', 'cfg-group');
      gMd.appendChild(makeGroupTitle('MARKDOWN MIRROR (`[markdown]`)'));
      const mdOff = !d.markdown_enabled;
      gMd.appendChild(makeRow(
        'Plaintext Markdown Mirror (`markdown.enabled`)',
        'Mirrors human-readable `.md` files under `<data_dir>/markdown/` (0700/0600 on Unix).',
        makeToggle(d.markdown_enabled, (v) => { d.markdown_enabled = v; renderSettingsPanel(); })
      ));
      gMd.appendChild(makeDisabledRow(
        'Mirror Private Episodes (`markdown.include_private_episodes`)',
        'Includes `visibility="private"` episodes in plaintext markdown.',
        makeToggle(d.markdown_include_private_episodes, (v) => { d.markdown_include_private_episodes = v; renderSettingsPanel(); }),
        mdOff
      ));
      gMd.appendChild(makeDisabledRow(
        'Mirror Agent self_core (`markdown.include_self_core`)',
        'Writes per-agent `agents/<id>/CORE.md` in plaintext.',
        makeToggle(d.markdown_include_self_core, (v) => { d.markdown_include_self_core = v; renderSettingsPanel(); }),
        mdOff
      ));
      gMd.appendChild(makeDisabledRow(
        'Mirror Private Agent Facts (`markdown.include_private_facts`)',
        'Includes agent-scoped private facts in `markdown/FACTS.md`.',
        makeToggle(d.markdown_include_private_facts, (v) => { d.markdown_include_private_facts = v; renderSettingsPanel(); }),
        mdOff
      ));
      if (d.markdown_enabled && (d.markdown_include_private_episodes || d.markdown_include_self_core || d.markdown_include_private_facts)) {
        gMd.appendChild(makeWarnNote(
          'PLAINTEXT PRIVACY BOUNDARY',
          'Private markdown files on disk bypass MCP caller isolation for local tools, OS indexers, and sleep agents with read_only / autonomous filesystem access.'
        ));
      }
      const syncMdBtn = el('button', 'mini-btn', state.syncingMarkdown ? 'SYNCING…' : 'SYNC MARKDOWN NOW');
      syncMdBtn.id = 'btn-sync-markdown';
      syncMdBtn.type = 'button';
      syncMdBtn.disabled = Boolean(state.syncingMarkdown);
      syncMdBtn.addEventListener('click', () => runSyncMarkdownNow(syncMdBtn));
      gMd.appendChild(makeRow(
        'Sync & Prune Markdown Mirror',
        'Regenerates & prunes `<data_dir>/markdown/` from saved `config.toml`.',
        syncMdBtn
      ));

      const g1 = el('div', 'cfg-group');
      g1.appendChild(makeGroupTitle('3-2-1 WAL-SAFE BACKUPS (`[backup]`)'));
      g1.appendChild(makeRow('Scheduled Backups Enabled', 'Native in-daemon backup scheduler (zero cron/launchd glue).', makeToggle(d.backup_enabled, (v) => { d.backup_enabled = v; })));
      g1.appendChild(makeRow('Backup Interval (`backup.interval_hours`)', 'How often to snapshot chronicle.db safely.', makeStepper(d.backup_interval_hours, { min: 1, max: 168, step: 1, unit: 'h' }, (v) => { d.backup_interval_hours = v; })));
      g1.appendChild(makeRow('Daily Retention (`backup.keep_daily`)', 'Daily snapshots retained per destination.', makeStepper(d.backup_keep_daily || 14, { min: 1, max: 365, step: 1, unit: 'd' }, (v) => { d.backup_keep_daily = v; })));
      g1.appendChild(makeRow('Weekly Retention (`backup.keep_weekly`)', 'Weekly snapshots retained per destination.', makeStepper(d.backup_keep_weekly ?? 4, { min: 0, max: 52, step: 1, unit: 'w' }, (v) => { d.backup_keep_weekly = v; })));
      g1.appendChild(makeRow(
        'Full Snapshot Retention (`backup.keep_full_snapshots`)',
        'Newest snapshots kept with full vectors (`-1` = keep all full, `0` = slim-only everywhere; older ones auto-demote to verified slim).',
        makeStepper(d.backup_keep_full_snapshots ?? 2, { min: -1, max: 365, step: 1 }, (v) => { d.backup_keep_full_snapshots = v; })
      ));
      const selCodec = makeSelect(
        [
          { value: 'zstd', label: 'ZSTD', sub: 'Faster & smaller' },
          { value: 'gzip', label: 'GZIP', sub: 'Universal (.gz)' },
        ],
        d.backup_compression || 'gzip',
        (nextVal) => { d.backup_compression = nextVal; renderSettingsDiff(); }
      );
      g1.appendChild(makeRow('Snapshot Compression (`backup.compression`)', 'Archive codec for new snapshots (`restore` reads both `.zst` and `.gz` transparently).', selCodec));
      g1.appendChild(makeRow(
        'Pre-Migration Rollback Window (`backup.pre_migration_retention_days`)',
        'Days before verified pre-migration rollback snapshots become eligible for scheduled pruning (`0` = keep forever).',
        makeStepper(d.backup_pre_migration_retention_days ?? 3, { min: 0, max: 365, step: 1, unit: 'd' }, (v) => { d.backup_pre_migration_retention_days = v; })
      ));
      g1.appendChild(makeRow('Always Include Slim DB (`backup.include_slim`)', 'Writes compact `chronicle-slim.db.{zst,gz}` without raw transcripts/vectors on every run.', makeToggle(d.backup_include_slim, (v) => { d.backup_include_slim = v; })));
      g1.appendChild(makeRow('Include Markdown in Vault & Snapshots (`backup.include_markdown`)', 'Bundles the `markdown/` mirror alongside DB snapshots & Git vault commits.', makeToggle(d.backup_include_markdown, (v) => { d.backup_include_markdown = v; })));
      g1.appendChild(makeRow('Restrict Backup Permissions 0700/0600 (`backup.restrict_permissions`)', 'Enforces owner-only Unix permissions on backup snapshots, replays & vault artifacts.', makeToggle(d.backup_restrict_permissions, (v) => { d.backup_restrict_permissions = v; })));
      g1.appendChild(makeRow('Mirror Raw Transcript Replays (`backup.include_transcripts`)', 'Copies RAW unredacted harness logs/DBs for lossless DR (secrets/tokens intact — keep destination private).', makeToggle(d.backup_include_transcripts, (v) => { d.backup_include_transcripts = v; })));

      const mountByPath = new Map((d.backup_dests || []).map((bd) => [bd.path, bd.mounted]));
      const g2 = el('div', 'cfg-group');
      g2.appendChild(makeGroupTitle('DESTINATION TARGETS (`backup.dest` / `backup.transcript_dest`)'));
      const subDest = el('div', 'cfg-sub-block');
      subDest.appendChild(appendKeyedLabel(el('span', 'cfg-label'), 'Database Snapshot Destinations (`backup.dest`)'));
      subDest.appendChild(makePathListEditor(
        d.backup_dests_configured || [],
        {
          placeholder: '/Volumes/ExternalDrive/kiroku-backups',
          emptyText: 'Empty uses default `<data_dir>/backups`.',
          statusFor: (p) => (mountByPath.has(p) ? { label: mountByPath.get(p) ? 'MOUNTED' : 'OFFLINE', cls: mountByPath.get(p) ? 'drive-status-pill ok' : 'drive-status-pill warn' } : null),
        },
        (next) => { d.backup_dests_configured = next; }
      ));
      const subTx = el('div', 'cfg-sub-block');
      subTx.appendChild(appendKeyedLabel(el('span', 'cfg-label'), 'Separate Transcript Replay Destinations (`backup.transcript_dest`)'));
      subTx.appendChild(makePathListEditor(
        d.backup_transcript_dests || [],
        { placeholder: '/Volumes/Archive/kiroku-replays', emptyText: 'Empty mirrors replays into `backup.dest`.' },
        (next) => { d.backup_transcript_dests = next; }
      ));
      g2.append(subDest, subTx);

      const gVault = el('div', 'cfg-group');
      gVault.appendChild(makeGroupTitle('OFFSITE GIT VAULT (`backup.vault_*`)'));
      const vaultWarn = makeWarnNote(
        'UNENCRYPTED GIT VAULT',
        'Stores plaintext markdown + slim DB (all semantic tiers) in Git history. Verify the remote is private; cleartext http:// pushes are blocked.'
      );
      vaultWarn.hidden = !(d.backup_vault_dir && d.backup_vault_dir.trim());
      gVault.appendChild(makeRow('Git Vault Directory (`backup.vault_dir`)', 'Private Git repo receiving markdown exports + slim DB.', makeTextInput(d.backup_vault_dir, '~/kiroku-vault', (v) => {
        d.backup_vault_dir = v;
        vaultWarn.hidden = !(v && v.trim());
      }, { optional: true })));
      gVault.appendChild(makeRow('Auto-Push Vault Commits (`backup.vault_push`)', 'Pushes to the configured Git remote after each snapshot commit.', makeToggle(d.backup_vault_push, (v) => { d.backup_vault_push = v; })));
      gVault.appendChild(makeRow('Include Redacted Replays in Vault (`backup.vault_replays`)', 'Mirrors secret-redacted transcripts into the Git vault.', makeToggle(d.backup_vault_replays, (v) => { d.backup_vault_replays = v; })));
      gVault.appendChild(makeRow(
        'Max Vault Git Commits (`backup.vault_keep_commits`)',
        'Bounds binary snapshot history via `commit-tree` + `git gc` + `--force-with-lease` (`3` default; `0` = unlimited append-only).',
        makeStepper(d.backup_vault_keep_commits ?? 3, { min: 0, max: 500, step: 1 }, (v) => { d.backup_vault_keep_commits = v; })
      ));
      gVault.appendChild(vaultWarn);
      host.append(gMd, g1, g2, gVault);
    } else if (state.settingsSection === 'security') {
      const g1 = el('div', 'cfg-group');
      const g1Head = makeGroupTitle('CRYPTOGRAPHIC INTEGRITY (`[integrity]`)');
      g1Head.classList.add('with-action');
      const btnProv = el('button', 'mini-btn accent', d.integrity_hmac_configured ? 'MANAGE HMAC KEY…' : 'PROVISION HMAC KEY…');
      btnProv.type = 'button';
      btnProv.addEventListener('click', () => openHmacProvisionModal());
      g1Head.appendChild(btnProv);
      g1.appendChild(g1Head);
      g1.appendChild(makeRow('HMAC-SHA256 Status', 'Secret key material is never read or exposed to the UI.', el('span', d.integrity_hmac_configured ? 'wired-pill' : 'tag-chip', d.integrity_hmac_configured ? 'HMAC-SHA256 ACTIVE' : 'UNKEYED SHA-256')));
      g1.appendChild(makeRow('External HMAC Key File (`integrity.key_file`)', 'Store outside `<data_dir>` (e.g. `~/.config/kiroku/hmac.key`).', makeTextInput(d.integrity_key_file, 'unset (unkeyed SHA-256)', (v) => { d.integrity_key_file = v; }, { optional: true })));
      const tierNote = el('div', 'sec-callout');
      tierNote.append(
        el('strong', '', 'TIER 1 BOUNDARY · '),
        document.createTextNode('External 0600 key files protect backups, Git vaults, and sandboxed/MCP-only agents; unrestricted same-UID shells share the local user boundary.')
      );
      g1.appendChild(tierNote);

      const gCore = el('div', 'cfg-group');
      gCore.appendChild(makeGroupTitle('SHARED CORE PROTECTION (`[core]`)'));
      const rosterSuggestions = uniqueValues([
        ...((state.overview && state.overview.lineages) || []).map((l) => l.agent_id),
        ...Object.keys(state.agentIdentities || {}),
        ...((d.aliases || []).map(([, target]) => target)),
      ])
        .map((id) => String(id || '').trim().toLowerCase())
        .filter((id) => id && !NON_AGENTS.has(id));
      const normCoreWriters = (list) => {
        const out = [];
        const seen = new Set();
        (list || []).forEach((raw) => {
          const v = String(raw || '').trim().toLowerCase();
          if (!v || v === 'group' || v === 'user' || seen.has(v)) return;
          seen.add(v);
          out.push(v);
        });
        return out;
      };
      gCore.appendChild(makeRow(
        'Shared Core Stewards (`core.shared_writers`)',
        'Lineages allowed to edit `group` & `user` cores directly. Empty allows any lineage; `self_core` stays open.',
        makeTagAutocomplete(d.core_shared_writers || [], rosterSuggestions, 'All lineages…', (next) => {
          d.core_shared_writers = normCoreWriters(next);
        })
      ));
      gCore.appendChild(makeRow(
        'Confirm Major Core Rewrites (`core.confirm_major_rewrites`)',
        'Pause-and-confirm when an update shrinks an existing section >50% or retains <35% of tokens.',
        makeToggle(d.core_confirm_major_rewrites !== false, (v) => { d.core_confirm_major_rewrites = v; })
      ));

      const g2 = el('div', 'cfg-group');
      g2.appendChild(makeGroupTitle('STREAMABLE HTTP MCP LISTENER (`[http]`)'));
      if (!state.tailscale && !state.tailscaleLoading) loadTailscaleStatus();
      const ts = state.tailscale;
      const curPort = (String(d.http_bind || '127.0.0.1:47717').split(':').pop() || '47717').replace(/[^0-9]/g, '') || '47717';
      const tsStrip = el('div', 'ts-strip' + (ts && ts.running && ts.ipv4 ? ' online' : ''));
      const tsLeft = el('div', 'ts-strip-left');
      tsLeft.appendChild(el('span', 'ts-dot'));
      if (state.tailscaleLoading && !ts) {
        tsLeft.appendChild(el('span', 'mono-dim', 'Checking Tailscale interface…'));
      } else if (ts && ts.running && ts.ipv4) {
        const hostLbl = ts.dns_name ? `${ts.ipv4} · ${ts.dns_name}` : ts.ipv4;
        tsLeft.append(el('span', 'mono-strong', 'TAILSCALE DETECTED'), el('span', 'mono-dim', hostLbl));
      } else if (ts && ts.installed) {
        tsLeft.append(el('span', 'mono-strong', 'TAILSCALE STOPPED'), el('span', 'mono-dim', 'Start Tailscale to enable 1-click tailnet bind.'));
      } else {
        tsLeft.append(el('span', 'mono-dim', 'TAILSCALE NOT DETECTED · Localhost bind recommended.'));
      }
      const tsPresets = el('div', 'ts-presets');
      const localBind = `127.0.0.1:${curPort}`;
      const btnLocal = el('button', 'mini-btn' + (d.http_bind === localBind ? ' accent' : ''), `LOCALHOST (${localBind})`);
      btnLocal.type = 'button';
      btnLocal.addEventListener('click', () => {
        d.http_bind = localBind;
        renderSettingsPanel();
        renderSettingsDiff();
      });
      tsPresets.appendChild(btnLocal);
      if (ts && ts.running && ts.ipv4) {
        const tsBind = `${ts.ipv4}:${curPort}`;
        const btnTs = el('button', 'mini-btn' + (d.http_bind === tsBind ? ' accent' : ''), `TAILSCALE (${tsBind})`);
        btnTs.type = 'button';
        btnTs.addEventListener('click', () => {
          d.http_bind = tsBind;
          d.http_enabled = true;
          renderSettingsPanel();
          renderSettingsDiff();
        });
        tsPresets.appendChild(btnTs);
      }
      const btnTsRefresh = el('button', 'mini-btn', 'RE-SCAN');
      btnTsRefresh.type = 'button';
      btnTsRefresh.disabled = state.tailscaleLoading;
      btnTsRefresh.addEventListener('click', () => loadTailscaleStatus(true));
      tsPresets.appendChild(btnTsRefresh);
      tsStrip.append(tsLeft, tsPresets);
      g2.appendChild(tsStrip);

      g2.appendChild(makeRow('Enable HTTP Listener (`http.enabled`)', 'Opt-in Streamable HTTP transport for Tailscale/remote & Windows shared daemon.', makeToggle(d.http_enabled, (v) => { d.http_enabled = v; renderSettingsPanel(); })));
      g2.appendChild(makeRow('Bind Address (`http.bind`)', 'Use `127.0.0.1:47717` for localhost or your Tailscale IP.', makeTextInput(d.http_bind, '127.0.0.1:47717', (v) => { d.http_bind = v; })));
      g2.appendChild(makeRow('Bearer Token File Override (`http.token_file`)', 'Empty auto-generates `0600` `<data_dir>/.http_token`.', makeTextInput(d.http_token_file, '<data_dir>/.http_token', (v) => { d.http_token_file = v; }, { optional: true })));
      g2.appendChild(makeRow(
        'Allowed Browser Origins (`http.allowed_origins`)',
        'Empty rejects all browser `Origin` headers (CSRF / DNS-rebinding protection).',
        makeTagAutocomplete(d.http_allowed_origins || [], [], 'Add allowed Origin URL…', (next) => { d.http_allowed_origins = next; })
      ));

      if (d.http_enabled || (state.configOriginal && state.configOriginal.http_enabled)) {
        const det = el('details', 'remote-helper');
        const sum = el('summary', '');
        sum.append(el('span', '', 'REMOTE CLIENT CONNECTION'), el('span', 'mono-dim', 'ENDPOINT & EPHEMERAL TOKEN COPY'));
        const body = el('div', 'remote-helper-body');
        const endpoint = `http://${d.http_bind || '127.0.0.1:47717'}/mcp`;
        const kvUrl = el('div', 'remote-kv');
        kvUrl.append(el('span', 'mono-dim', 'MCP ENDPOINT'), el('span', 'remote-val', endpoint));
        const btnCopyUrl = el('button', 'mini-btn', 'COPY URL');
        btnCopyUrl.type = 'button';
        btnCopyUrl.addEventListener('click', () => copyText(endpoint, 'Endpoint URL copied'));
        kvUrl.appendChild(btnCopyUrl);

        const kvTok = el('div', 'remote-kv');
        kvTok.append(el('span', 'mono-dim', 'BEARER TOKEN'), el('span', 'mono-dim', d.http_token_file || '<data_dir>/.http_token'));
        const btnCopyTok = el('button', 'mini-btn accent', 'COPY TOKEN (30s AUTO-CLEAR)');
        btnCopyTok.type = 'button';
        btnCopyTok.addEventListener('click', async () => {
          btnCopyTok.disabled = true;
          try {
            const res = await invoke('copy_http_token_ephemeral');
            showToast(`Bearer token copied directly to clipboard (auto-clears in ${res.clear_after_secs}s)`);
          } catch (err) {
            showToast(String(err), true);
          } finally {
            btnCopyTok.disabled = false;
          }
        });
        kvTok.appendChild(btnCopyTok);
        body.append(kvUrl, kvTok, el('div', 'mono-dim', 'Raw bearer token never enters UI memory or logs; clipboard auto-clears after 30s.'));
        det.append(sum, body);
        g2.appendChild(det);
      }
      host.append(g1, gCore, g2);
    }
  }

  const SLEEP_AGENT_FIELDS = [
    ['harness', (sa) => sa.harness || null],
    ['model', (sa) => (sa.model && sa.model !== 'default' ? sa.model : null)],
    ['profile', (sa) => sa.profile || null],
    ['tool_policy', (sa) => sa.tool_policy || 'kiroku_only'],
    ['dream_on_idle', (sa) => !!sa.dream_on_idle],
    ['allow_web', (sa) => !!sa.allow_web],
    ['allow_unrestricted_tools', (sa) => !!sa.allow_unrestricted_tools],
    ['single_pass', (sa) => !!sa.single_pass],
    ['workdir', (sa) => sa.workdir || null],
    ['agenda', (sa) => sa.agenda || null],
    ['timeout_secs', (sa) => (sa.timeout_secs != null ? Number(sa.timeout_secs) : null)],
    ['timeout_mode', (sa) => sa.timeout_mode || null],
    ['pass2_timeout_secs', (sa) => (sa.pass2_timeout_secs != null ? Number(sa.pass2_timeout_secs) : null)],
    ['pass2_timeout_mode', (sa) => sa.pass2_timeout_mode || null],
  ];

  // Keyed by agent_id; a config that lists one id twice keeps both, the second as "id (2)".
  function sleepAgentsById(list) {
    const map = new Map();
    (list || []).forEach((sa) => {
      const id = (sa.agent_id || '').toLowerCase();
      let key = id;
      for (let n = 2; map.has(key); n++) key = `${id} (${n})`;
      map.set(key, sa);
    });
    return map;
  }

  const tomlKey = (k) => (/^[A-Za-z0-9_-]+$/.test(k) ? k : JSON.stringify(k));

  function pushMapDiffs(fields, table, beforePairs, afterPairs) {
    const before = new Map(beforePairs || []);
    const after = new Map(afterPairs || []);
    const keys = [...new Set([...before.keys(), ...after.keys()])].sort();
    keys.forEach((k) => {
      const a = before.has(k) ? before.get(k) : null;
      const b = after.has(k) ? after.get(k) : null;
      if (a !== b) fields.push([`[${table}] ${tomlKey(k)}`, a, b]);
    });
  }

  function computeConfigDiffs() {
    const orig = state.configOriginal, d = state.configDraft;
    if (!orig || !d) return [];
    const fields = [
      ['[defaults] agent_id', orig.default_agent_id, d.default_agent_id],
      ['[defaults] timezone', orig.timezone, d.timezone],
      ['[boot] brief_budget_bytes', orig.boot_brief_budget_bytes, d.boot_brief_budget_bytes],
      ['[user] aliases', orig.user_aliases || [], d.user_aliases || []],
      ['[watcher] enabled', orig.watcher_enabled, d.watcher_enabled],
      ['[watcher] interval_secs', orig.watcher_interval_secs, d.watcher_interval_secs],
      ['[watcher] embed_new_turns', orig.watcher_embed_new_turns, d.watcher_embed_new_turns],
      ['[embedder] backend', orig.embedder_backend, d.embedder_backend],
      ['[embedder] model', orig.embedder_model, d.embedder_model],
      ['[embedder] execution_provider', orig.embedder_execution_provider || 'cpu', d.embedder_execution_provider || 'cpu'],
      ['[embedder] device_id', Number(orig.embedder_device_id || 0), Number(d.embedder_device_id || 0)],
      ['[embedder] http_url', orig.embedder_http_url || null, d.embedder_http_url || null],
      ['[embedder] dims', orig.embedder_dims ?? null, d.embedder_dims ?? null],
      ['[embedder] min_similarity', orig.embedder_min_similarity ?? null, d.embedder_min_similarity ?? null],
      ['[embedder] chunk_chars', orig.embedder_chunk_chars ?? null, d.embedder_chunk_chars ?? null],
      ['[embedder] chunk_overlap_chars', orig.embedder_chunk_overlap_chars ?? null, d.embedder_chunk_overlap_chars ?? null],
      ['[embedder] query_prefix', orig.embedder_query_prefix || null, d.embedder_query_prefix || null],
      ['[embedder] doc_prefix', orig.embedder_doc_prefix || null, d.embedder_doc_prefix || null],
      ['[embedder] model_sha256', orig.embedder_model_sha256 || null, d.embedder_model_sha256 || null],
      ['[embedder] ort_sha256', orig.embedder_ort_sha256 || null, d.embedder_ort_sha256 || null],
      ['[embedder] storage_quant', orig.embedder_storage_quant || 'auto', d.embedder_storage_quant || 'auto'],
      ['[embedder] idle_unload_secs', Number(orig.embedder_idle_unload_secs ?? 300), Number(d.embedder_idle_unload_secs ?? 300)],
      ['[search] vector_cache_quant', orig.vector_cache_quant, d.vector_cache_quant],
      ['[search] recency_weight', orig.recency_weight, d.recency_weight],
      ['[search] recency_half_life_days', orig.recency_half_life_days, d.recency_half_life_days],
      ['[reranker] enabled', orig.reranker_enabled, d.reranker_enabled],
      ['[reranker] url', orig.reranker_url || null, d.reranker_url || null],
      ['[reranker] model', orig.reranker_model || null, d.reranker_model || null],
      ['[reranker] candidates', orig.reranker_candidates, d.reranker_candidates],
      ['[reranker] max_doc_chars', orig.reranker_max_doc_chars, d.reranker_max_doc_chars],
      ['[reranker] timeout_secs', orig.reranker_timeout_secs, d.reranker_timeout_secs],
      ['[sleep] enabled', orig.sleep_enabled, d.sleep_enabled],
      ['[sleep] interval_hours', orig.sleep_interval_hours, d.sleep_interval_hours],
      ['[sleep] idle_mins', orig.sleep_idle_mins, d.sleep_idle_mins],
      ['[sleep] timeout_secs', orig.sleep_timeout_secs, d.sleep_timeout_secs],
      ['[sleep] timeout_mode', orig.sleep_timeout_mode || 'soft', d.sleep_timeout_mode || 'soft'],
      ['[sleep] pass2_timeout_secs', orig.sleep_pass2_timeout_secs ?? null, d.sleep_pass2_timeout_secs ?? null],
      ['[sleep] pass2_timeout_mode', orig.sleep_pass2_timeout_mode || null, d.sleep_pass2_timeout_mode || null],
      ['[sleep] soft_grace_secs', orig.sleep_soft_grace_secs ?? 300, d.sleep_soft_grace_secs ?? 300],
      ['[sleep] startup_stall_secs', orig.sleep_startup_stall_secs ?? 300, d.sleep_startup_stall_secs ?? 300],
      ['[sleep] sandbox_dir', orig.sleep_sandbox_dir || null, d.sleep_sandbox_dir || null],
      ['[sleep] shared_workspace', Boolean(orig.sleep_shared_workspace), Boolean(d.sleep_shared_workspace)],
      ['[markdown] enabled', orig.markdown_enabled, d.markdown_enabled],
      ['[markdown] include_private_episodes', orig.markdown_include_private_episodes, d.markdown_include_private_episodes],
      ['[markdown] include_self_core', orig.markdown_include_self_core, d.markdown_include_self_core],
      ['[markdown] include_private_facts', orig.markdown_include_private_facts, d.markdown_include_private_facts],
      ['[backup] enabled', orig.backup_enabled, d.backup_enabled],
      ['[backup] interval_hours', orig.backup_interval_hours, d.backup_interval_hours],
      ['[backup] keep_daily', orig.backup_keep_daily, d.backup_keep_daily],
      ['[backup] keep_weekly', orig.backup_keep_weekly, d.backup_keep_weekly],
      ['[backup] keep_full_snapshots', orig.backup_keep_full_snapshots ?? 2, d.backup_keep_full_snapshots ?? 2],
      ['[backup] compression', orig.backup_compression || 'gzip', d.backup_compression || 'gzip'],
      ['[backup] pre_migration_retention_days', orig.backup_pre_migration_retention_days ?? 3, d.backup_pre_migration_retention_days ?? 3],
      ['[backup] include_slim', orig.backup_include_slim, d.backup_include_slim],
      ['[backup] include_markdown', orig.backup_include_markdown, d.backup_include_markdown],
      ['[backup] restrict_permissions', orig.backup_restrict_permissions, d.backup_restrict_permissions],
      ['[backup] include_transcripts', orig.backup_include_transcripts, d.backup_include_transcripts],
      ['[backup] dest', orig.backup_dests_configured || [], d.backup_dests_configured || []],
      ['[backup] transcript_dest', orig.backup_transcript_dests || [], d.backup_transcript_dests || []],
      ['[backup] vault_dir', orig.backup_vault_dir || null, d.backup_vault_dir || null],
      ['[backup] vault_push', orig.backup_vault_push, d.backup_vault_push],
      ['[backup] vault_replays', orig.backup_vault_replays, d.backup_vault_replays],
      ['[backup] vault_keep_commits', orig.backup_vault_keep_commits ?? 3, d.backup_vault_keep_commits ?? 3],
      ['[paths] hermes_profiles', orig.paths_hermes_profiles || [], d.paths_hermes_profiles || []],
      ['[paths] hermes_sources', orig.paths_hermes_sources ?? null, d.paths_hermes_sources ?? null],
      ['[paths] hermes_state_db', orig.paths_hermes_state_db || null, d.paths_hermes_state_db || null],
      ['[paths] t3_userdata_dir', orig.paths_t3_userdata_dir || null, d.paths_t3_userdata_dir || null],
      ['[paths] claude_projects_dir', orig.paths_claude_projects_dir || null, d.paths_claude_projects_dir || null],
      ['[paths] opencode_db_path', orig.paths_opencode_db_path || null, d.paths_opencode_db_path || null],
      ['[paths] grok_sessions_dir', orig.paths_grok_sessions_dir || null, d.paths_grok_sessions_dir || null],
      ['[paths] codex_sessions_dir', orig.paths_codex_sessions_dir || null, d.paths_codex_sessions_dir || null],
      ['[paths] cursor_dir', orig.paths_cursor_dir || null, d.paths_cursor_dir || null],
      ['[paths] antigravity_dirs', orig.paths_antigravity_dirs || [], d.paths_antigravity_dirs || []],
      ['[paths] pi_omp_dirs', orig.paths_pi_omp_dirs || [], d.paths_pi_omp_dirs || []],
      ['[paths] extra_transcript_dirs', orig.paths_extra_transcript_dirs || [], d.paths_extra_transcript_dirs || []],
      ['[updates] check_enabled', orig.updates_check_enabled, d.updates_check_enabled],
      ['[updates] check_interval_hours', orig.updates_check_interval_hours, d.updates_check_interval_hours],
      ['[updates] auto_sync_harnesses', orig.updates_auto_sync_harnesses, d.updates_auto_sync_harnesses],
      ['[integrity] key_file', orig.integrity_key_file || null, d.integrity_key_file || null],
      ['[core] shared_writers', orig.core_shared_writers || [], d.core_shared_writers || []],
      ['[core] confirm_major_rewrites', orig.core_confirm_major_rewrites !== false, d.core_confirm_major_rewrites !== false],
      ['[http] enabled', orig.http_enabled, d.http_enabled],
      ['[http] bind', orig.http_bind, d.http_bind],
      ['[http] token_file', orig.http_token_file || null, d.http_token_file || null],
      ['[http] allowed_origins', orig.http_allowed_origins || [], d.http_allowed_origins || []],
      ['[rigor] mode', orig.rigor_mode, d.rigor_mode],
      ['[rigor] fact_scope', orig.rigor_fact_scope, d.rigor_fact_scope],
      ['[rigor] categories', orig.rigor_categories || [], d.rigor_categories || []],
      ['[rigor] projects', orig.rigor_projects || [], d.rigor_projects || []],
      ['[rigor] prior_art_on_write', orig.rigor_prior_art_on_write, d.rigor_prior_art_on_write],
      ['[rigor] prior_art_top_k', orig.rigor_prior_art_top_k, d.rigor_prior_art_top_k],
      ['[rigor] gate_pinned_unverified', orig.rigor_gate_pinned_unverified, d.rigor_gate_pinned_unverified],
      ['[rigor] gate_core_speculation', orig.rigor_gate_core_speculation, d.rigor_gate_core_speculation],
      ['[rigor] sleep_drift_audit', orig.rigor_sleep_drift_audit, d.rigor_sleep_drift_audit],
      ['[rigor] sleep_eureka_sweep', orig.rigor_sleep_eureka_sweep, d.rigor_sleep_eureka_sweep],
      ['[rigor] eureka_wake_sleep', orig.rigor_eureka_wake_sleep, d.rigor_eureka_wake_sleep],
      ['[rigor] entropy_min_samples', orig.rigor_entropy_min_samples, d.rigor_entropy_min_samples],
    ];
    pushMapDiffs(fields, 'aliases', orig.aliases, d.aliases);
    pushMapDiffs(fields, 'avatars', orig.avatars, d.avatars);
    pushMapDiffs(fields, 'workspace_aliases', orig.workspace_aliases, d.workspace_aliases);
    const before = sleepAgentsById(orig.sleep_agents), after = sleepAgentsById(d.sleep_agents);
    after.forEach((sa, key) => {
      const oa = before.get(key);
      const pfx = `[sleep.agents.${key}]`;
      if (!oa) { fields.push([`${pfx} +`, null, sa]); return; }
      SLEEP_AGENT_FIELDS.forEach(([name, read]) => fields.push([`${pfx} ${name}`, read(oa), read(sa)]));
    });
    before.forEach((oa, key) => { if (!after.has(key)) fields.push([`[sleep.agents.${key}] -`, oa, null]); });
    return fields.filter(([, a, b]) => JSON.stringify(a) !== JSON.stringify(b));
  }

  // Group staged edits into the TOML tables they belong to.
  function groupConfigDiffs(diffs) {
    const groups = new Map();
    diffs.forEach(([path, a, b]) => {
      const cutAt = path.lastIndexOf('] ') + 1;
      const table = path.slice(0, cutAt);
      if (!groups.has(table)) groups.set(table, []);
      groups.get(table).push([path.slice(cutAt + 1), a, b]);
    });
    return [...groups].map(([table, rows]) => {
      const m = /^\[sleep\.agents\.(.+)\]$/.exec(table);
      return m ? { head: '[[sleep.agents]]', agent: m[1], rows } : { head: table, agent: null, rows };
    });
  }

  function buildConfigSaveRequest() {
    const orig = state.configOriginal, d = state.configDraft;
    if (!orig || !d) return null;
    const scalarSpecs = [
      ['defaults', 'agent_id', orig.default_agent_id, d.default_agent_id],
      ['defaults', 'timezone', orig.timezone, d.timezone],
      ['boot', 'brief_budget_bytes', orig.boot_brief_budget_bytes, d.boot_brief_budget_bytes],
      ['user', 'aliases', orig.user_aliases || [], d.user_aliases || []],
      ['watcher', 'enabled', orig.watcher_enabled, d.watcher_enabled],
      ['watcher', 'interval_secs', orig.watcher_interval_secs, d.watcher_interval_secs],
      ['watcher', 'embed_new_turns', orig.watcher_embed_new_turns, d.watcher_embed_new_turns],
      ['embedder', 'backend', orig.embedder_backend, d.embedder_backend],
      ['embedder', 'model', orig.embedder_model, d.embedder_model],
      ['embedder', 'execution_provider', orig.embedder_execution_provider || 'cpu', d.embedder_execution_provider || 'cpu'],
      ['embedder', 'device_id', Number(orig.embedder_device_id || 0), Number(d.embedder_device_id || 0)],
      ['embedder', 'http_url', orig.embedder_http_url || null, d.embedder_http_url || null],
      ['embedder', 'dims', orig.embedder_dims ?? null, d.embedder_dims ?? null],
      ['embedder', 'min_similarity', orig.embedder_min_similarity ?? null, d.embedder_min_similarity ?? null],
      ['embedder', 'chunk_chars', orig.embedder_chunk_chars ?? null, d.embedder_chunk_chars ?? null],
      ['embedder', 'chunk_overlap_chars', orig.embedder_chunk_overlap_chars ?? null, d.embedder_chunk_overlap_chars ?? null],
      ['embedder', 'query_prefix', orig.embedder_query_prefix || null, d.embedder_query_prefix || null],
      ['embedder', 'doc_prefix', orig.embedder_doc_prefix || null, d.embedder_doc_prefix || null],
      ['embedder', 'model_sha256', orig.embedder_model_sha256 || null, d.embedder_model_sha256 || null],
      ['embedder', 'ort_sha256', orig.embedder_ort_sha256 || null, d.embedder_ort_sha256 || null],
      ['embedder', 'storage_quant', orig.embedder_storage_quant || 'auto', d.embedder_storage_quant || 'auto'],
      ['embedder', 'idle_unload_secs', Number(orig.embedder_idle_unload_secs ?? 300), Number(d.embedder_idle_unload_secs ?? 300)],
      ['search', 'vector_cache_quant', orig.vector_cache_quant, d.vector_cache_quant],
      ['search', 'recency_weight', orig.recency_weight, d.recency_weight],
      ['search', 'recency_half_life_days', orig.recency_half_life_days, d.recency_half_life_days],
      ['reranker', 'enabled', orig.reranker_enabled, d.reranker_enabled],
      ['reranker', 'url', orig.reranker_url || null, d.reranker_url || null],
      ['reranker', 'model', orig.reranker_model || null, d.reranker_model || null],
      ['reranker', 'candidates', orig.reranker_candidates, d.reranker_candidates],
      ['reranker', 'max_doc_chars', orig.reranker_max_doc_chars, d.reranker_max_doc_chars],
      ['reranker', 'timeout_secs', orig.reranker_timeout_secs, d.reranker_timeout_secs],
      ['sleep', 'enabled', orig.sleep_enabled, d.sleep_enabled],
      ['sleep', 'interval_hours', orig.sleep_interval_hours, d.sleep_interval_hours],
      ['sleep', 'idle_mins', orig.sleep_idle_mins, d.sleep_idle_mins],
      ['sleep', 'timeout_secs', orig.sleep_timeout_secs, d.sleep_timeout_secs],
      ['sleep', 'timeout_mode', orig.sleep_timeout_mode || 'soft', d.sleep_timeout_mode || 'soft'],
      ['sleep', 'pass2_timeout_secs', orig.sleep_pass2_timeout_secs ?? null, d.sleep_pass2_timeout_secs ?? null],
      ['sleep', 'pass2_timeout_mode', orig.sleep_pass2_timeout_mode || null, d.sleep_pass2_timeout_mode || null],
      ['sleep', 'soft_grace_secs', orig.sleep_soft_grace_secs ?? 300, d.sleep_soft_grace_secs ?? 300],
      ['sleep', 'startup_stall_secs', orig.sleep_startup_stall_secs ?? 300, d.sleep_startup_stall_secs ?? 300],
      ['sleep', 'sandbox_dir', orig.sleep_sandbox_dir || null, d.sleep_sandbox_dir || null],
      ['sleep', 'shared_workspace', Boolean(orig.sleep_shared_workspace), Boolean(d.sleep_shared_workspace)],
      ['markdown', 'enabled', orig.markdown_enabled, d.markdown_enabled],
      ['markdown', 'include_private_episodes', orig.markdown_include_private_episodes, d.markdown_include_private_episodes],
      ['markdown', 'include_self_core', orig.markdown_include_self_core, d.markdown_include_self_core],
      ['markdown', 'include_private_facts', orig.markdown_include_private_facts, d.markdown_include_private_facts],
      ['backup', 'enabled', orig.backup_enabled, d.backup_enabled],
      ['backup', 'interval_hours', orig.backup_interval_hours, d.backup_interval_hours],
      ['backup', 'keep_daily', orig.backup_keep_daily, d.backup_keep_daily],
      ['backup', 'keep_weekly', orig.backup_keep_weekly, d.backup_keep_weekly],
      ['backup', 'keep_full_snapshots', orig.backup_keep_full_snapshots ?? 2, d.backup_keep_full_snapshots ?? 2],
      ['backup', 'compression', orig.backup_compression || 'gzip', d.backup_compression || 'gzip'],
      ['backup', 'pre_migration_retention_days', orig.backup_pre_migration_retention_days ?? 3, d.backup_pre_migration_retention_days ?? 3],
      ['backup', 'include_slim', orig.backup_include_slim, d.backup_include_slim],
      ['backup', 'include_markdown', orig.backup_include_markdown, d.backup_include_markdown],
      ['backup', 'restrict_permissions', orig.backup_restrict_permissions, d.backup_restrict_permissions],
      ['backup', 'include_transcripts', orig.backup_include_transcripts, d.backup_include_transcripts],
      ['backup', 'dest', orig.backup_dests_configured || [], d.backup_dests_configured || []],
      ['backup', 'transcript_dest', orig.backup_transcript_dests || [], d.backup_transcript_dests || []],
      ['backup', 'vault_dir', orig.backup_vault_dir || null, d.backup_vault_dir || null],
      ['backup', 'vault_push', orig.backup_vault_push, d.backup_vault_push],
      ['backup', 'vault_replays', orig.backup_vault_replays, d.backup_vault_replays],
      ['backup', 'vault_keep_commits', orig.backup_vault_keep_commits ?? 3, d.backup_vault_keep_commits ?? 3],
      ['paths', 'hermes_profiles', orig.paths_hermes_profiles || [], d.paths_hermes_profiles || []],
      ['paths', 'hermes_sources', orig.paths_hermes_sources ?? null, d.paths_hermes_sources ?? null],
      ['paths', 'hermes_state_db', orig.paths_hermes_state_db || null, d.paths_hermes_state_db || null],
      ['paths', 't3_userdata_dir', orig.paths_t3_userdata_dir || null, d.paths_t3_userdata_dir || null],
      ['paths', 'claude_projects_dir', orig.paths_claude_projects_dir || null, d.paths_claude_projects_dir || null],
      ['paths', 'opencode_db_path', orig.paths_opencode_db_path || null, d.paths_opencode_db_path || null],
      ['paths', 'grok_sessions_dir', orig.paths_grok_sessions_dir || null, d.paths_grok_sessions_dir || null],
      ['paths', 'codex_sessions_dir', orig.paths_codex_sessions_dir || null, d.paths_codex_sessions_dir || null],
      ['paths', 'cursor_dir', orig.paths_cursor_dir || null, d.paths_cursor_dir || null],
      ['paths', 'antigravity_dirs', orig.paths_antigravity_dirs || [], d.paths_antigravity_dirs || []],
      ['paths', 'pi_omp_dirs', orig.paths_pi_omp_dirs || [], d.paths_pi_omp_dirs || []],
      ['paths', 'extra_transcript_dirs', orig.paths_extra_transcript_dirs || [], d.paths_extra_transcript_dirs || []],
      ['updates', 'check_enabled', orig.updates_check_enabled, d.updates_check_enabled],
      ['updates', 'check_interval_hours', orig.updates_check_interval_hours, d.updates_check_interval_hours],
      ['updates', 'auto_sync_harnesses', orig.updates_auto_sync_harnesses, d.updates_auto_sync_harnesses],
      ['integrity', 'key_file', orig.integrity_key_file || null, d.integrity_key_file || null],
      ['core', 'shared_writers', orig.core_shared_writers || [], d.core_shared_writers || []],
      ['core', 'confirm_major_rewrites', orig.core_confirm_major_rewrites !== false, d.core_confirm_major_rewrites !== false],
      ['http', 'enabled', orig.http_enabled, d.http_enabled],
      ['http', 'bind', orig.http_bind, d.http_bind],
      ['http', 'token_file', orig.http_token_file || null, d.http_token_file || null],
      ['http', 'allowed_origins', orig.http_allowed_origins || [], d.http_allowed_origins || []],
      ['rigor', 'mode', orig.rigor_mode, d.rigor_mode],
      ['rigor', 'fact_scope', orig.rigor_fact_scope, d.rigor_fact_scope],
      ['rigor', 'categories', orig.rigor_categories || [], d.rigor_categories || []],
      ['rigor', 'projects', orig.rigor_projects || [], d.rigor_projects || []],
      ['rigor', 'prior_art_on_write', orig.rigor_prior_art_on_write, d.rigor_prior_art_on_write],
      ['rigor', 'prior_art_top_k', orig.rigor_prior_art_top_k, d.rigor_prior_art_top_k],
      ['rigor', 'gate_pinned_unverified', orig.rigor_gate_pinned_unverified, d.rigor_gate_pinned_unverified],
      ['rigor', 'gate_core_speculation', orig.rigor_gate_core_speculation, d.rigor_gate_core_speculation],
      ['rigor', 'sleep_drift_audit', orig.rigor_sleep_drift_audit, d.rigor_sleep_drift_audit],
      ['rigor', 'sleep_eureka_sweep', orig.rigor_sleep_eureka_sweep, d.rigor_sleep_eureka_sweep],
      ['rigor', 'eureka_wake_sleep', orig.rigor_eureka_wake_sleep, d.rigor_eureka_wake_sleep],
      ['rigor', 'entropy_min_samples', orig.rigor_entropy_min_samples, d.rigor_entropy_min_samples],
    ];
    const changes = [];
    scalarSpecs.forEach(([section, key, a, b]) => {
      if (JSON.stringify(a) !== JSON.stringify(b)) changes.push({ section, key, value: b });
    });
    const addMapChanges = (section, beforePairs, afterPairs) => {
      const before = new Map(beforePairs || []);
      const after = new Map(afterPairs || []);
      const keys = [...new Set([...before.keys(), ...after.keys()])].sort();
      keys.forEach((key) => {
        const a = before.has(key) ? before.get(key) : null;
        const b = after.has(key) ? after.get(key) : null;
        if (a !== b) changes.push({ section, key, value: b });
      });
    };
    addMapChanges('aliases', orig.aliases, d.aliases);
    addMapChanges('avatars', orig.avatars, d.avatars);
    addMapChanges('workspace_aliases', orig.workspace_aliases, d.workspace_aliases);

    const sleepChanged = JSON.stringify(orig.sleep_agents || []) !== JSON.stringify(d.sleep_agents || []);
    return {
      expected_sha256: orig.config_sha256 || '',
      changes,
      sleep_agents: sleepChanged ? (d.sleep_agents || []) : null,
      reload_daemon: true,
    };
  }

  function elevatedChangesIn(req) {
    if (!req) return [];
    const flagged = [];
    req.changes.forEach((c) => {
      if (c.section === 'http' || (c.section === 'integrity' && c.key === 'key_file') || (c.section === 'backup' && c.key === 'vault_push')) {
        flagged.push(`[${c.section}].${c.key}`);
      }
    });
    if (req.sleep_agents) {
      const before = sleepAgentsById(state.configOriginal.sleep_agents);
      const after = sleepAgentsById(req.sleep_agents);
      const privKeys = ['tool_policy', 'allow_unrestricted_tools', 'allow_web', 'workdir', 'agenda'];
      after.forEach((sa, key) => {
        const oa = before.get(key);
        const touched = !oa
          ? (sa.tool_policy && sa.tool_policy !== 'kiroku_only') || sa.allow_unrestricted_tools || sa.allow_web || sa.workdir || sa.agenda
          : privKeys.some((k) => JSON.stringify(oa[k] || null) !== JSON.stringify(sa[k] || null));
        if (touched) flagged.push(`[[sleep.agents]] ${sa.agent_id}`);
      });
    }
    return flagged;
  }

  async function saveStagedConfig({ confirmed = false } = {}) {
    if (state.configSaving) return;
    const orig = state.configOriginal;
    if (!orig || orig.config_error) {
      showToast('Fix config.toml syntax error before saving.', true);
      return;
    }
    const req = buildConfigSaveRequest();
    if (!req || (!req.changes.length && !req.sleep_agents)) return;

    const elevated = elevatedChangesIn(req);
    if (elevated.length && !confirmed) {
      state.pendingElevatedConfirm = true;
      if (state.view !== 'settings') switchView('settings');
      renderSettingsDiff();
      return;
    }

    state.pendingElevatedConfirm = false;
    state.configSaving = true;
    renderSettingsDiff();
    const prevCfg = state.configOriginal ? JSON.parse(JSON.stringify(state.configOriginal)) : null;
    try {
      const res = await invoke('save_config_patch', { req });
      const [cfg, ops, rig, slp, ids] = await Promise.all([
        invoke('get_config_redacted'),
        invoke('get_ops_snapshot'),
        invoke('get_rigor_snapshot'),
        invoke('get_sleep_state'),
        invoke('get_agent_identities'),
      ]);
      state.configOriginal = cfg;
      state.configDraft = JSON.parse(JSON.stringify(cfg));
      state.ops = ops;
      state.rigorSnap = rig;
      state.sleepState = slp;
      state.agentIdentities = {};
      ids.forEach((it) => { state.agentIdentities[(it.agent_id || '').toLowerCase()] = it; });
      renderConfigPath(cfg);
      if (ops) {
        $('footer-dot').className = 'pulse-dot ' + (ops.daemon_socket_present ? 'online' : 'offline');
        $('footer-daemon').textContent = ops.daemon_socket_present ? 'ONLINE' : 'OFFLINE';
        $('footer-pid').textContent = ops.daemon_pid ? `PID ${ops.daemon_pid}` : 'PID --';
      }
      if (state.view === 'dreaming') renderDreaming();
      if (state.view === 'ops') renderOps();
      renderSettingsPanel();
      renderSettingsDiff();
      const reloadNote = res.daemon_reloaded
        ? ` · Daemon reloaded${res.daemon_pid ? ` (PID ${res.daemon_pid})` : ''}`
        : (res.warning ? ` · ${res.warning}` : '');
      showToast(`Saved ${res.applied_changes} change${res.applied_changes === 1 ? '' : 's'} to config.toml${reloadNote}`);

      // Offer guided re-embedding whenever the active embedder model, backend, dims, or chunking changed
      const reembedChanges = detectReembedChanges(prevCfg, cfg);
      if (reembedChanges && reembedChanges.items.length) {
        refreshIndexProgress();
        openReembedModal(reembedChanges.items, reembedChanges.rechunk);
      }
    } catch (err) {
      reportFault('CONFIG SAVE FAILED')(err);
    } finally {
      state.configSaving = false;
      renderSettingsDiff();
    }
  }

  function renderSettingsDiff() {
    const orig = state.configOriginal;
    if (!orig || !state.configDraft) return;
    const diffs = computeConfigDiffs();
    const baseline = orig.exists ? 'Matches config.toml.' : 'No config.toml found. Saving will create it.';
    const blocked = Boolean(orig.config_error);
    const canSave = Boolean(diffs.length) && !blocked && !state.configSaving;
    if (!diffs.length) state.pendingElevatedConfirm = false;

    syncDreamHeader();
    syncSettingsNavBadges();
    const sum = $('dream-diff-summary');
    sum.textContent = state.configSaving
      ? 'SAVING & RELOADING…'
      : diffs.length ? `${diffs.length} STAGED · UNSAVED` : baseline;
    sum.className = diffs.length ? 'mono-bright' : 'mono-dim';
    ['btn-dream-reset', 'btn-dream-open-diff', 'btn-reset-cfg', 'btn-copy-diff'].forEach((id) => { $(id).disabled = !diffs.length || state.configSaving; });
    const saveBtn = $('btn-save-cfg');
    const dreamSave = $('btn-dream-save');
    saveBtn.disabled = !canSave;
    const saveLbl = saveBtn.querySelector('.btn-lbl') || saveBtn;
    saveLbl.textContent = state.configSaving
      ? 'SAVING & RELOADING…'
      : (diffs.length ? `SAVE & RELOAD (${diffs.length})` : 'SAVE & RELOAD');
    dreamSave.disabled = !canSave;
    dreamSave.textContent = state.configSaving ? 'SAVING…' : 'SAVE & RELOAD';

    const confirmBox = $('settings-save-confirm');
    clear(confirmBox);
    if (state.pendingElevatedConfirm && canSave) {
      const elevated = elevatedChangesIn(buildConfigSaveRequest());
      if (elevated.length) {
        confirmBox.classList.remove('hidden');
        confirmBox.appendChild(el('div', 'mono-strong', 'CONFIRM PRIVILEGE / NETWORK CHANGES'));
        confirmBox.appendChild(el('div', 'mono-dim', elevated.join(', ')));
        const row = el('div', 'reader-actions');
        const btnOk = el('button', 'mini-btn accent', 'CONFIRM & SAVE');
        btnOk.type = 'button';
        btnOk.addEventListener('click', () => saveStagedConfig({ confirmed: true }));
        const btnNo = el('button', 'mini-btn', 'CANCEL');
        btnNo.type = 'button';
        btnNo.addEventListener('click', () => { state.pendingElevatedConfirm = false; renderSettingsDiff(); });
        row.append(btnOk, btnNo);
        confirmBox.appendChild(row);
      } else {
        confirmBox.classList.add('hidden');
      }
    } else {
      confirmBox.classList.add('hidden');
    }

    const host = $('settings-diff-body');
    clear(host);
    if (!diffs.length) { host.appendChild(el('div', 'diff-ctx', baseline)); return; }
    host.appendChild(el('div', 'diff-ctx', `${diffs.length} staged change${diffs.length === 1 ? '' : 's'} — preserves comments, backs up config.toml.bak, reloads daemon.`));
    groupConfigDiffs(diffs).forEach(({ head, agent, rows }) => {
      const whole = rows.find(([k]) => k === '+' || k === '-');
      if (whole) {
        const [sign, a, b] = whole;
        const cls = sign === '+' ? 'diff-add' : 'diff-del';
        const sa = b || a;
        host.appendChild(el('div', `diff-sec ${cls}`, `${sign} ${head} ${agent}`));
        host.appendChild(el('div', cls, `${sign} agent_id = ${JSON.stringify(sa.agent_id)}`));
        SLEEP_AGENT_FIELDS.forEach(([name, read]) => {
          const v = read(sa);
          if (v) host.appendChild(el('div', cls, `${sign} ${name} = ${JSON.stringify(v)}`));
        });
        return;
      }
      host.appendChild(el('div', 'diff-sec', agent ? `${head}  # ${agent}` : head));
      rows.forEach(([k, a, b]) => {
        if (a !== null) host.appendChild(el('div', 'diff-del', `- ${k} = ${JSON.stringify(a)}`));
        if (b !== null) host.appendChild(el('div', 'diff-add', `+ ${k} = ${JSON.stringify(b)}`));
      });
    });
  }

  function patchEmbedDownloadProgress(payload, hostOverride = null) {
    const host = hostOverride || $('settings-main');
    if (!host || !payload || !payload.preset) return false;
    const boxes = host.querySelectorAll('.embed-dl-progress');
    let box = null;
    for (let i = 0; i < boxes.length; i += 1) {
      if (boxes[i].dataset.dlPreset === payload.preset || boxes[i].dataset.dlPreset === '*') {
        box = boxes[i];
        break;
      }
    }
    if (!box) return false;
    const pct = Math.max(0, Math.min(100, Number(payload.percent || 0)));
    const dlMb = Number(payload.downloaded_bytes || 0) / (1024 * 1024);
    const totMb = payload.total_bytes ? (Number(payload.total_bytes) / (1024 * 1024)) : Number(box.dataset.dlDiskMb || 0);
    const bps = Number(payload.speed_bps || 0);
    const speedTxt = bps >= 1024 * 1024
      ? `${(bps / (1024 * 1024)).toFixed(1)} MB/s`
      : bps >= 1024
        ? `${Math.round(bps / 1024)} KB/s`
        : '';
    const etaTxt = payload.eta_secs !== null && payload.eta_secs !== undefined
      ? `ETA ${fmtDurShort(payload.eta_secs)}`
      : '';
    const leftTxt = payload.phase === 'verifying'
      ? 'VERIFYING SHA-256…'
      : totMb > 0
        ? `${pct.toFixed(0)}% · ${Math.round(dlMb)} / ${Math.round(totMb)} MB`
        : `${pct.toFixed(0)}%`;
    const rightTxt = payload.phase === 'verifying'
      ? ''
      : [speedTxt, etaTxt].filter(Boolean).join(' · ') || 'CONNECTING…';
    const pctEl = box.querySelector('.embed-dl-pct');
    const metaEl = box.querySelector('.embed-dl-meta');
    const fillEl = box.querySelector('.embed-dl-fill');
    if (pctEl && pctEl.textContent !== leftTxt) pctEl.textContent = leftTxt;
    if (metaEl && metaEl.textContent !== rightTxt) metaEl.textContent = rightTxt;
    if (fillEl) fillEl.style.width = `${Math.max(4, pct).toFixed(1)}%`;
    return true;
  }

  let lastTrayRowsSig = '';
  function renderTrayPopover() {
    if (!state.ops) return;
    const cfg = state.configOriginal;
    const online = Boolean(state.ops.daemon_socket_present);
    const pop = $('tray-popover');
    if (pop) pop.classList.toggle('offline', !online);
    const btnStart = $('tray-act-start');
    const btnRestart = $('tray-act-restart');
    const btnStop = $('tray-act-stop');
    if (btnStart) {
      btnStart.classList.toggle('hidden', online);
      btnStart.disabled = state.daemonBusy;
    }
    if (btnRestart) {
      btnRestart.classList.toggle('hidden', !online);
      btnRestart.disabled = state.daemonBusy;
    }
    if (btnStop) {
      btnStop.classList.toggle('hidden', !online);
      btnStop.disabled = state.daemonBusy;
    }

    const host = $('tray-rows');
    if (!host) return;
    const watcherOn = Boolean(cfg && cfg.watcher_enabled);
    const watcherVal = cfg ? (watcherOn ? `${cfg.watcher_interval_secs}s poll` : 'OFF') : '—';

    const sleepOn = Boolean(cfg && cfg.sleep_enabled);
    const sleepAgents = cfg ? cfg.sleep_agents.length : 0;
    const sleepVal = cfg
      ? (sleepOn ? `${cfg.sleep_interval_hours}h · ${sleepAgents} ${sleepAgents === 1 ? 'agent' : 'agents'}` : 'OFF')
      : '—';

    const backupOn = Boolean(cfg && cfg.backup_enabled);
    const mountedCount = cfg ? cfg.backup_dests.filter((d) => d.mounted).length : 0;
    const totalDests = cfg ? cfg.backup_dests.length : 0;
    const backupWarn = backupOn && totalDests > 0 && mountedCount < totalDests;
    const backupVal = cfg
      ? (backupOn ? `${cfg.backup_interval_hours}h · ${mountedCount}/${totalDests} mounted` : 'OFF')
      : '—';

    const cv = state.verifyResult;
    const heads = state.ops.integrity_heads || [];
    const algo = heads.some((h) => String(h.algo || '').toLowerCase().includes('hmac'))
      ? 'HMAC-256'
      : 'SHA-256';
    let chainDot = 'cyan';
    let chainVal = 'VERIFYING…';
    let chainTone = '';
    if (cv && cv.ok) {
      chainDot = 'ok';
      chainVal = `VERIFIED · ${algo}`;
      chainTone = '';
    } else if (cv && !cv.ok) {
      chainDot = 'fault';
      chainVal = `TAMPER (${cv.anomaly_count || 1})`;
      chainTone = 'fault';
    } else if (!state.verifyingChain && (!state.overview || state.overview.chain_scopes <= 0)) {
      chainDot = '';
      chainVal = 'NO SEALS';
      chainTone = 'muted';
    }

    const items = [
      {
        key: 'WATCHER',
        val: watcherVal,
        dot: watcherOn ? 'ok' : '',
        tone: watcherOn ? '' : 'muted',
        go: () => jumpToSetting('watcher'),
      },
      {
        key: 'DREAMING',
        val: sleepVal,
        dot: sleepOn ? 'cyan' : '',
        tone: sleepOn ? '' : 'muted',
        go: () => switchView('dreaming'),
      },
      {
        key: 'BACKUPS',
        val: backupVal,
        dot: !backupOn ? '' : (backupWarn ? 'warn' : 'ok'),
        tone: !backupOn ? 'muted' : (backupWarn ? 'warn' : ''),
        go: () => jumpToSetting('backup'),
      },
      {
        key: 'INTEGRITY',
        val: chainVal,
        dot: chainDot,
        tone: chainTone,
        go: () => switchView('ops'),
      },
    ];

    const sig = items.map((r) => `${r.key}:${r.val}:${r.dot}:${r.tone}`).join('|');
    if (sig === lastTrayRowsSig && host.childElementCount === items.length) return;
    lastTrayRowsSig = sig;
    clear(host);
    items.forEach((it) => {
      const btn = el('button', 'tray-row');
      btn.type = 'button';
      const l = el('span', 'tray-row-l');
      l.append(el('span', `tray-row-dot ${it.dot}`.trim()), el('span', 'tray-row-k', it.key));
      const r = el('span', 'tray-row-r');
      r.append(el('span', `tray-row-v ${it.tone}`.trim(), it.val), el('span', 'tray-row-chev', '›'));
      btn.append(l, r);
      btn.addEventListener('click', () => {
        if (pop) pop.classList.add('hidden');
        it.go();
      });
      host.appendChild(btn);
    });
  }

  async function loadTailscaleStatus(force = false) {
    if (state.tailscaleLoading && !force) return;
    state.tailscaleLoading = true;
    try {
      state.tailscale = await invoke('detect_tailscale');
    } catch {
      state.tailscale = { installed: false, running: false, ipv4: null, dns_name: null, tailnet_name: null };
    } finally {
      state.tailscaleLoading = false;
      if (state.view === 'settings' && state.settingsSection === 'security') renderSettingsPanel();
    }
  }

  const hmacOpen = () => {
    const bd = $('hmac-backdrop');
    return Boolean(bd && !bd.classList.contains('hidden'));
  };

  function closeHmacProvisionModal() {
    if (state.hmacModal && state.hmacModal.busy) return;
    const bd = $('hmac-backdrop');
    if (bd) bd.classList.add('hidden');
    state.hmacModal = null;
  }

  function openHmacProvisionModal() {
    const d = state.configDraft || state.configOriginal;
    state.hmacModal = {
      keyPath: (d && (d.integrity_key_file || d.recommended_hmac_key_path)) || '~/.config/kiroku/hmac.key',
      useExisting: Boolean(d && d.integrity_key_file),
      runReseal: true,
      busy: false,
      result: null,
      error: null,
    };
    const bd = $('hmac-backdrop');
    if (bd) bd.classList.remove('hidden');
    renderHmacProvisionModal();
  }

  function renderHmacProvisionModal() {
    const m = state.hmacModal;
    const body = $('hmac-modal-body');
    const status = $('hmac-modal-status');
    const acts = $('hmac-modal-actions');
    if (!m || !body || !acts) return;
    clear(body);
    clear(acts);

    const intro = el('div', 'sec-callout');
    intro.append(
      el('strong', '', 'TIER 1 CRYPTOGRAPHIC SEAL UPGRADE · '),
      document.createTextNode('Generates a 256-bit OS CSPRNG key written atomically (0600, O_CREAT|O_EXCL) outside <data_dir>, backups, and Git repos. Raw key bytes never cross IPC into the UI.')
    );
    body.appendChild(intro);

    const fPath = el('div', 'hmac-field');
    fPath.appendChild(el('span', 'meta-k', 'EXTERNAL KEY FILE PATH'));
    const inp = el('input', 'tact-input');
    inp.type = 'text';
    inp.autocomplete = 'off';
    inp.spellcheck = false;
    inp.value = m.keyPath;
    inp.disabled = m.busy || Boolean(m.result);
    inp.addEventListener('input', (e) => { m.keyPath = e.target.value; });
    fPath.appendChild(inp);
    body.appendChild(fPath);

    const mkCheck = (checked, title, desc, onChange) => {
      const lbl = el('label', 'hmac-check-row');
      const cb = el('input');
      cb.type = 'checkbox';
      cb.checked = checked;
      cb.disabled = m.busy || Boolean(m.result);
      cb.addEventListener('change', (e) => onChange(e.target.checked));
      const info = el('div');
      info.append(el('div', 'mono-strong', title), el('div', 'mono-dim', desc));
      lbl.append(cb, info);
      return lbl;
    };

    body.appendChild(mkCheck(
      m.useExisting,
      'Use an existing external key file',
      'Leave unchecked to generate a fresh 256-bit key (never overwrites existing files).',
      (v) => { m.useExisting = v; }
    ));
    body.appendChild(mkCheck(
      m.runReseal,
      'Run WAL-safe backup + reseal chains under HMAC-SHA256',
      'Snapshots chronicle.db first, runs `kiroku verify --reseal --force-rebuild-chain`, reloads daemon, and re-verifies.',
      (v) => { m.runReseal = v; }
    ));

    const warn = el('div', 'hmac-warn');
    warn.textContent = 'RECOVERY REMINDER: Back up this key file offline separately from your database backups. Losing the key breaks verification of HMAC seals until you explicitly reseal.';
    body.appendChild(warn);

    if (m.error) {
      const errBox = el('div', 'hmac-result-box err', m.error);
      body.appendChild(errBox);
    }
    if (m.result) {
      const r = m.result;
      const okBox = el('div', 'hmac-result-box');
      okBox.append(
        el('div', 'mono-strong', `${r.created_new ? 'CREATED 0600 KEY' : 'BOUND EXISTING KEY'} · ${r.key_path_display}`),
        el('div', '', `config.toml updated · ${r.reseal_ok ? (r.verified_ok ? 'Chains resealed & VERIFIED under HMAC-SHA256' : 'Chains resealed') : 'Run `kiroku verify --reseal --force-rebuild-chain` to upgrade existing seals'}`)
      );
      if (r.backup_summary) okBox.appendChild(el('div', 'mono-dim', `Pre-upgrade backup: ${r.backup_summary}`));
      body.appendChild(okBox);
    }

    if (status) {
      status.textContent = m.busy ? 'Provisioning key & resealing chains…' : (m.result ? 'HMAC-SHA256 active' : 'Zero key bytes touch WebView');
    }

    if (m.result) {
      const btnDone = el('button', 'mini-btn accent', 'DONE');
      btnDone.type = 'button';
      btnDone.addEventListener('click', closeHmacProvisionModal);
      acts.appendChild(btnDone);
    } else {
      const btnCancel = el('button', 'mini-btn', 'CANCEL');
      btnCancel.type = 'button';
      btnCancel.disabled = m.busy;
      btnCancel.addEventListener('click', closeHmacProvisionModal);

      const btnGo = el('button', 'mini-btn accent', m.busy ? 'WORKING…' : (m.runReseal ? 'PROVISION & RESEAL' : 'PROVISION KEY'));
      btnGo.type = 'button';
      btnGo.disabled = m.busy;
      btnGo.addEventListener('click', async () => {
        m.busy = true;
        m.error = null;
        renderHmacProvisionModal();
        try {
          const res = await invoke('provision_hmac_key', {
            req: {
              key_path: m.keyPath.trim() || null,
              use_existing: m.useExisting,
              run_reseal: m.runReseal,
              expected_config_sha256: state.configOriginal ? state.configOriginal.config_sha256 : null,
            },
          });
          m.result = res;
          await refreshAll({ background: true });
          showToast(`HMAC-SHA256 key configured at ${res.key_path_display}`);
        } catch (err) {
          m.error = String(err);
        } finally {
          m.busy = false;
          renderHmacProvisionModal();
        }
      });
      acts.append(btnCancel, btnGo);
    }
  }

  const isDebugToolsEnabled = () => Boolean(state.buildInfo && state.buildInfo.debug_tools);

  // ---- CUSTOMIZABLE KEYBINDS ENGINE (PERSISTED IN LOCALSTORAGE) ----
  const IS_MAC = /Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent || '');
  const KEYBINDS_STORAGE_KEY = 'kiroku.keybinds.v1';
  const KEYBIND_DEFS = [
    { id: 'cmdk', label: 'Command Palette', desc: 'Open semantic command & settings palette', def: 'Mod+k', global: true },
    { id: 'spotlight', label: 'Search All Memory', desc: 'Open global search across all memory tiers', def: '/', global: false },
    { id: 'spotlight_mod', label: 'Search All Memory (Chord)', desc: 'Modifier shortcut for global memory search', def: 'Mod+f', global: true },
    { id: 'view_chronicle', label: 'View: 01 Chronicle', desc: 'Switch to Chronicle feed & reader', def: '1', global: false },
    { id: 'view_graph', label: 'View: 02 Causal Graph', desc: 'Switch to 2D/3D Causal Graph', def: '2', global: false },
    { id: 'view_memory', label: 'View: 03 Memory & Facts', desc: 'Switch to Core Memory & Facts Ledger', def: '3', global: false },
    { id: 'view_dreaming', label: 'View: 04 Dreaming', desc: 'Switch to Sleep, Permissions & Rigor', def: '4', global: false },
    { id: 'view_ops', label: 'View: 05 Ops & MCP', desc: 'Switch to Seal Heads & Harness Wiring', def: '5', global: false },
    { id: 'view_settings', label: 'View: 06 Settings', desc: 'Switch to Settings & TOML Diff', def: '6', global: false },
    { id: 'open_graph', label: 'Open Episode in Graph', desc: 'Jump from selected Chronicle item into Graph', def: 'g', global: false },
    { id: 'feed_next', label: 'Next Feed Item', desc: 'Select next episode, chapter, or raw turn', def: 'j', global: false },
    { id: 'feed_prev', label: 'Previous Feed Item', desc: 'Select previous episode, chapter, or raw turn', def: 'k', global: false },
    { id: 'toggle_theme', label: 'Toggle Dark / Light Theme', desc: 'Optional chord to flip Gunmetal / Paper theme', def: '', global: true },
    { id: 'refresh', label: 'Refresh Snapshot', desc: 'Optional chord to reload DB & daemon telemetry', def: '', global: true },
  ];

  let keybindOverrides = {};
  let recordingKeybindId = null;

  function loadKeybinds() {
    keybindOverrides = {};
    try {
      const raw = localStorage.getItem(KEYBINDS_STORAGE_KEY);
      if (raw) {
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed === 'object') {
          KEYBIND_DEFS.forEach((def) => {
            if (typeof parsed[def.id] === 'string') keybindOverrides[def.id] = parsed[def.id];
          });
        }
      }
    } catch (_) { /* ignore */ }
  }

  function persistKeybinds() {
    try {
      if (Object.keys(keybindOverrides).length) {
        localStorage.setItem(KEYBINDS_STORAGE_KEY, JSON.stringify(keybindOverrides));
      } else {
        localStorage.removeItem(KEYBINDS_STORAGE_KEY);
      }
    } catch (_) { /* ignore */ }
  }

  function getKeybind(id) {
    if (Object.prototype.hasOwnProperty.call(keybindOverrides, id)) return keybindOverrides[id];
    const def = KEYBIND_DEFS.find((d) => d.id === id);
    return def ? def.def : '';
  }

  function normalizeEventCombo(e) {
    const k = e.key;
    if (!k || ['Meta', 'Control', 'Alt', 'Shift', 'CapsLock', 'Dead', 'Unidentified'].includes(k)) return null;
    const parts = [];
    if (e.metaKey || e.ctrlKey) parts.push('Mod');
    if (e.altKey) parts.push('Alt');
    const lower = k.length === 1 ? k.toLowerCase() : k;
    // Include Shift only when paired with another modifier or a non-printable/letter key
    if (e.shiftKey && (parts.length > 0 || (k.length === 1 && /[a-z]/i.test(k)) || k.length > 1)) {
      parts.push('Shift');
    }
    parts.push(lower === ' ' ? 'Space' : lower);
    return parts.join('+');
  }

  function formatKeybind(combo) {
    if (!combo) return '—';
    const parts = combo.split('+');
    const key = parts.pop();
    const mods = parts.map((m) => {
      if (m === 'Mod') return IS_MAC ? '⌘' : 'Ctrl';
      if (m === 'Alt') return IS_MAC ? '⌥' : 'Alt';
      if (m === 'Shift') return IS_MAC ? '⇧' : 'Shift';
      return m;
    });
    const prettyKey = key === 'Space' ? 'Space' : key.length === 1 ? key.toUpperCase() : key;
    return IS_MAC ? `${mods.join('')}${prettyKey}` : [...mods, prettyKey].join('+');
  }

  function matchesKeybind(e, id) {
    const target = getKeybind(id);
    if (!target) return false;
    return normalizeEventCombo(e) === target;
  }

  function syncKeybindHints() {
    const cmdkLabel = formatKeybind(getKeybind('cmdk'));
    const spotLabel = formatKeybind(getKeybind('spotlight'));
    const btnCmdk = $('btn-cmdk');
    if (btnCmdk) {
      btnCmdk.title = getKeybind('cmdk') ? `Command Palette · ${cmdkLabel}` : 'Command Palette';
      btnCmdk.setAttribute('aria-label', btnCmdk.title);
    }
    const kbdCmdk = $('cmdk-trigger-kbd');
    if (kbdCmdk) {
      kbdCmdk.textContent = cmdkLabel;
      kbdCmdk.classList.toggle('hidden', !getKeybind('cmdk'));
    }
    const kbdSpot = $('search-kbd-hint');
    if (kbdSpot) {
      kbdSpot.textContent = spotLabel;
      kbdSpot.classList.toggle('hidden', !getKeybind('spotlight'));
    }
  }

  function setKeybind(id, combo) {
    const def = KEYBIND_DEFS.find((d) => d.id === id);
    if (!def) return;
    let conflictLabel = null;
    if (combo) {
      KEYBIND_DEFS.forEach((other) => {
        if (other.id !== id && getKeybind(other.id) === combo) {
          keybindOverrides[other.id] = '';
          conflictLabel = other.label;
        }
      });
    }
    if (combo === def.def) delete keybindOverrides[id];
    else keybindOverrides[id] = combo;
    persistKeybinds();
    syncKeybindHints();
    syncSettingsNavBadges();
    if (state.view === 'settings' && state.settingsSection === 'keybinds') renderSettingsPanel();
    if (conflictLabel) {
      showToast(`Bound "${def.label}" to ${formatKeybind(combo)} (unbound conflicting "${conflictLabel}")`);
    } else if (combo) {
      showToast(`Bound "${def.label}" to ${formatKeybind(combo)}`);
    } else {
      showToast(`Unbound "${def.label}"`);
    }
  }

  function renderKeybindsGroup() {
    const box = el('div', 'cfg-group');
    const head = makeGroupTitle('KEYBOARD SHORTCUTS (LOCAL UI)');
    head.classList.add('with-action');
    const hasCustom = Object.keys(keybindOverrides).length > 0;
    const btnResetAll = el('button', 'mini-btn', 'RESET ALL');
    btnResetAll.type = 'button';
    btnResetAll.disabled = !hasCustom;
    btnResetAll.addEventListener('click', () => {
      recordingKeybindId = null;
      keybindOverrides = {};
      persistKeybinds();
      syncKeybindHints();
      syncSettingsNavBadges();
      renderSettingsPanel();
      showToast('Restored all keyboard shortcuts to defaults');
    });
    head.appendChild(btnResetAll);
    box.appendChild(head);

    KEYBIND_DEFS.forEach((def) => {
      const cur = getKeybind(def.id);
      const isRec = recordingKeybindId === def.id;
      const isCustom = cur !== def.def;
      const ctrl = el('div', 'keybind-ctrl');
      const cap = el(
        'button',
        'keybind-cap' + (isRec ? ' recording' : '') + (!cur && !isRec ? ' unbound' : ''),
        isRec ? 'PRESS KEYS…' : (cur ? formatKeybind(cur) : 'UNBOUND')
      );
      cap.type = 'button';
      cap.title = isRec ? 'Press new key combo (Backspace unbinds, Esc cancels)' : 'Click to rebind';
      cap.addEventListener('click', () => {
        recordingKeybindId = isRec ? null : def.id;
        renderSettingsPanel();
      });
      ctrl.appendChild(cap);
      if (isCustom && !isRec) {
        const btnRst = el('button', 'mini-btn', 'RESET');
        btnRst.type = 'button';
        btnRst.addEventListener('click', () => setKeybind(def.id, def.def));
        ctrl.appendChild(btnRst);
      }
      box.appendChild(makeRow(def.label, def.desc, ctrl));
    });
    return box;
  }

  // ---- ⌘K SEMANTIC COMMAND PALETTE (iOS-STYLE DEEP SETTINGS, DIALS & ACTIONS) ----
  function flashBeacon(elTarget) {
    if (!elTarget) return;
    elTarget.scrollIntoView({ behavior: 'smooth', block: 'center' });
    elTarget.classList.remove('setting-beacon');
    void elTarget.offsetWidth;
    elTarget.classList.add('setting-beacon');
    setTimeout(() => elTarget.classList.remove('setting-beacon'), 1500);
  }

  function jumpToSetting(section, matchNeedle) {
    switchView('settings');
    state.settingsSection = section;
    document.querySelectorAll('.set-nav-btn').forEach((b) => b.classList.toggle('active', b.dataset.sec === section));
    renderSettingsPanel();
    if (!matchNeedle) return;
    const needle = String(matchNeedle).toLowerCase();
    requestAnimationFrame(() => {
      const host = $('settings-main');
      if (!host) return;
      const leafCandidates = host.querySelectorAll('.cfg-row, .lineage-reg-card, .model-card, .embed-model-row');
      const groupCandidates = host.querySelectorAll('.cfg-group');
      let hit = null;
      for (const node of leafCandidates) {
        if ((node.textContent || '').toLowerCase().includes(needle)) {
          hit = node;
          break;
        }
      }
      if (!hit) {
        for (const node of groupCandidates) {
          if ((node.textContent || '').toLowerCase().includes(needle)) {
            hit = node;
            break;
          }
        }
      }
      if (hit) flashBeacon(hit);
    });
  }

  function jumpToDreaming(matchNeedle) {
    switchView('dreaming');
    if (!matchNeedle) return;
    const needle = String(matchNeedle).toLowerCase();
    requestAnimationFrame(() => {
      const view = $('view-dreaming');
      if (!view) return;
      const leafCandidates = view.querySelectorAll('.cfg-row, .dream-agent-card, .rigor-status-banner');
      const groupCandidates = view.querySelectorAll('.cfg-group');
      let hit = null;
      for (const node of leafCandidates) {
        if ((node.textContent || '').toLowerCase().includes(needle)) {
          hit = node;
          break;
        }
      }
      if (!hit) {
        for (const node of groupCandidates) {
          if ((node.textContent || '').toLowerCase().includes(needle)) {
            hit = node;
            break;
          }
        }
      }
      if (hit) flashBeacon(hit);
    });
  }

  function jumpToHarness(slug) {
    switchView('ops');
    state.selectedHarnessSlug = slug;
    syncWizardBudgetFromContext();
    renderHarnessWizard();
    requestAnimationFrame(() => {
      const active = document.querySelector('#harness-grid .harness-card.active');
      if (active) flashBeacon(active);
    });
  }

  function parseByteToken(raw) {
    const m = String(raw || '').trim().toLowerCase().match(/^(\d+(?:\.\d+)?)\s*(k|kb|kib|b)?$/);
    if (!m) return null;
    const n = Number(m[1]);
    if (!Number.isFinite(n)) return null;
    const mult = (m[2] && m[2].startsWith('k')) ? 1024 : 1;
    const bytes = Math.round(n * mult);
    if (bytes < 2048 || bytes > 49152) return null;
    return bytes;
  }

  function dynamicCommandsFor(rawQuery) {
    const q = rawQuery.trim();
    if (!q) return [];
    const low = q.toLowerCase();
    const out = [];
    const d = state.configDraft;

    // Direct budget setter: "budget 16k", "brief 32768", "16k", "8192"
    const budgetMatch = low.match(/^(?:(?:boot|brief|budget)\s+)*(\d+(?:\.\d+)?\s*(?:k|kb|kib|b)?)$/);
    if (budgetMatch) {
      const bytes = parseByteToken(budgetMatch[1]);
      if (bytes) {
        if (d) {
          out.push({
            group: 'DIRECT DIAL',
            label: `Stage Boot Brief Budget → ${fmtNum(bytes)} B (${Math.round(bytes / 1024)} KiB)`,
            sub: 'Settings › General · boot.brief_budget_bytes',
            val: `${bytes} B`,
            valTone: 'accent',
            hint: 'STAGE',
            priority: 180,
            run: () => {
              d.boot_brief_budget_bytes = bytes;
              renderSettingsDiff();
              jumpToSetting('general', 'boot.brief_budget_bytes');
              showToast(`Staged boot.brief_budget_bytes = ${bytes} B (click SAVE & RELOAD)`);
            },
          });
        }
        out.push({
          group: 'DIRECT DIAL',
          label: `Set MCP Wiring Brief Budget → ${fmtNum(bytes)} B`,
          sub: `Ops & MCP › ${(selectedHarness() && selectedHarness().name) || 'Selected Harness'} · KIROKU_BRIEF_BUDGET`,
          val: `${bytes} B`,
          valTone: 'accent',
          hint: 'OPS',
          priority: 170,
          run: () => {
            switchView('ops');
            state.wizardBudget = bytes;
            renderWizardBudgetStepper();
            updateWizardPreview();
          },
        });
      }
    }

    // Direct Research Rigor mode: "rigor off|advisory|strict"
    const rigorMatch = low.match(/^(?:rigor|epistemic)\s+(off|advisory|strict)$/);
    if (rigorMatch && d) {
      const mode = rigorMatch[1];
      out.push({
        group: 'DIRECT DIAL',
        label: `Stage Research Rigor Mode → ${mode.toUpperCase()}`,
        sub: 'Dreaming › Research Rigor · rigor.mode',
        val: mode.toUpperCase(),
        valTone: mode === 'off' ? '' : 'accent',
        hint: 'STAGE',
        priority: 180,
        run: () => {
          d.rigor_mode = mode;
          renderSettingsDiff();
          jumpToDreaming('rigor.mode');
          showToast(`Staged rigor.mode = "${mode}" (click SAVE & RELOAD)`);
        },
      });
    }

    // Direct Theme shortcuts: "system", "light", "dark", "paper", "gunmetal"
    if (/^(?:theme\s+)?(system|auto)$/.test(low) && state.themePref !== 'system') {
      out.push({
        group: 'DIRECT DIAL',
        label: 'Switch UI Theme → System Sync',
        sub: `Appearance · Follow OS (${state.osAppTheme.toUpperCase()})`,
        val: 'SYSTEM',
        valTone: 'accent',
        hint: 'THEME',
        priority: 175,
        run: () => setThemePreference('system'),
      });
    } else if (/^(?:theme\s+)?(light|paper)$/.test(low) && state.themePref !== 'light') {
      out.push({
        group: 'DIRECT DIAL',
        label: 'Switch UI Theme → Archival Paper Light',
        sub: 'Appearance · Light Mode',
        val: 'LIGHT',
        valTone: 'accent',
        hint: 'THEME',
        priority: 175,
        run: () => setThemePreference('light'),
      });
    } else if (/^(?:theme\s+)?(dark|gunmetal)$/.test(low) && state.themePref !== 'dark') {
      out.push({
        group: 'DIRECT DIAL',
        label: 'Switch UI Theme → Gunmetal Dark',
        sub: 'Appearance · Dark Mode',
        val: 'DARK',
        valTone: 'accent',
        hint: 'THEME',
        priority: 175,
        run: () => setThemePreference('dark'),
      });
    }

    // Direct Menu Bar / Tray icon shortcuts: "tray mono", "tray color"
    if (/^(?:tray|menubar|menu bar)\s+(mono|monochrome)$/.test(low)) {
      out.push({
        group: 'DIRECT DIAL',
        label: 'Set Menu Bar / Tray Icon → Monochrome',
        sub: `Appearance · Tone: ${state.trayMode.toUpperCase()}`,
        val: 'MONO',
        valTone: 'accent',
        hint: 'TRAY',
        priority: 172,
        run: () => setTrayAppearance('monochrome', state.trayMode),
      });
    } else if (/^(?:tray|menubar|menu bar)\s+(color|colored)$/.test(low)) {
      out.push({
        group: 'DIRECT DIAL',
        label: 'Set Menu Bar / Tray Icon → Colored',
        sub: `Appearance · Tone: ${state.trayMode.toUpperCase()}`,
        val: 'COLOR',
        valTone: 'accent',
        hint: 'TRAY',
        priority: 172,
        run: () => setTrayAppearance('colored', state.trayMode),
      });
    }

    // Direct Timezone lookup: "tz utc", "timezone tokyo", "tz new_york"
    const tzMatch = low.match(/^(?:tz|timezone)\s+(.+)$/);
    if (tzMatch && d) {
      const needle = tzMatch[1].trim().replace(/\s+/g, '_');
      const zones = timezoneOptions(d.timezone).filter((z) => z.value.toLowerCase().includes(needle)).slice(0, 4);
      zones.forEach((z, idx) => {
        out.push({
          group: 'DIRECT DIAL',
          label: `Stage Timezone → ${z.value}`,
          sub: 'Settings › General · defaults.timezone',
          val: z.sub || 'IANA',
          valTone: 'accent',
          hint: 'STAGE',
          priority: 170 - idx,
          run: () => {
            d.timezone = z.value;
            renderSettingsDiff();
            jumpToSetting('general', 'defaults.timezone');
            showToast(`Staged defaults.timezone = ${z.value}`);
          },
        });
      });
    }

    // Direct Avatar picker: "avatar neon", "pfp opus", "crop leona"
    const avMatch = low.match(/^(?:avatar|pfp|icon|crop|photo)\s+([a-z0-9_-]+)$/);
    if (avMatch) {
      const needle = avMatch[1];
      const lineages = ((state.overview && state.overview.lineages) || []).map((l) => l.agent_id);
      const hit = lineages.find((id) => id.toLowerCase().includes(needle));
      if (hit) {
        out.push({
          group: 'DIRECT DIAL',
          label: `Choose & Crop Avatar → ${hit.toUpperCase()}`,
          sub: 'Settings › Lineages / Avatars › 1:1 Square Editor',
          val: '256×256',
          valTone: 'accent',
          hint: 'AVATAR',
          priority: 178,
          run: () => {
            jumpToSetting('lineages', hit);
            openAvatarPicker(hit);
          },
        });
      }
    }

    // Direct Graph 2D/3D jump
    if (low === '2d' || low === 'graph 2d') {
      out.push({
        group: 'DIRECT DIAL',
        label: 'Causal Graph → 2D Layered Focus',
        sub: '02 Graph · Dimension Mode',
        val: '2D',
        valTone: 'accent',
        hint: 'GRAPH',
        priority: 170,
        run: () => { switchView('graph'); state._setGraphDim(false); },
      });
    } else if (low === '3d' || low === 'graph 3d') {
      out.push({
        group: 'DIRECT DIAL',
        label: 'Causal Graph → 3D Orbital Nebula',
        sub: '02 Graph · Dimension Mode',
        val: '3D',
        valTone: 'accent',
        hint: 'GRAPH',
        priority: 170,
        run: () => { switchView('graph'); state._setGraphDim(true); },
      });
    }

    return out;
  }

  function buildSettingsCatalog() {
    const d = state.configDraft || state.configOriginal;
    const onOff = (b) => (b ? 'ON' : 'OFF');
    const onTone = (b) => (b ? 'on' : '');
    const items = [
      {
        group: 'SETTINGS',
        label: 'UI Theme Mode (System / Dark / Light)',
        sub: 'General · Appearance & OS Sync',
        val: state.themePref.toUpperCase(),
        valTone: state.themePref === 'system' ? 'accent' : '',
        keywords: 'theme dark light system sync auto appearance paper gunmetal os',
        hint: 'DIAL',
        run: () => jumpToSetting('general', 'UI Theme Mode'),
      },
      {
        group: 'SETTINGS',
        label: 'Menu Bar / System Tray Icon Style & Tone',
        sub: 'General · Monochrome / Colored · System / Dark / Light',
        val: `${state.trayStyle === 'colored' ? 'COLOR' : 'MONO'} · ${state.trayMode.toUpperCase()}`,
        keywords: 'menubar menu bar tray icon monochrome colored light dark system badge dot dock',
        hint: 'DIAL',
        run: () => jumpToSetting('general', 'Icon'),
      },
      {
        group: 'SETTINGS',
        label: 'Automatically Launch Kiroku Chronicle at Login',
        sub: 'General · OS Login Startup (LaunchAgent / Run / XDG)',
        val: state.autostart ? onOff(state.autostart.app_enabled) : '',
        valTone: state.autostart ? onTone(state.autostart.app_enabled) : '',
        keywords: 'autostart launch login boot startup app desktop chronicle',
        hint: 'OS',
        run: () => jumpToSetting('general', 'Automatically Launch Kiroku Chronicle'),
      },
      {
        group: 'SETTINGS',
        label: 'Automatically Launch Kiroku Daemon at Login',
        sub: 'General · Background Server Login Service (launchd / Run / systemd)',
        val: state.autostart ? onOff(state.autostart.daemon_enabled) : '',
        valTone: state.autostart ? onTone(state.autostart.daemon_enabled) : '',
        keywords: 'autostart launch login boot startup daemon server service launchd systemd',
        hint: 'OS',
        run: () => jumpToSetting('general', 'Automatically Launch Kiroku Daemon'),
      },
      {
        group: 'SETTINGS',
        label: 'Default Fallback Lineage',
        sub: 'General · defaults.agent_id',
        val: d ? String(d.default_agent_id || 'default').toUpperCase() : '',
        keywords: 'default fallback lineage agent identity who',
        hint: 'DIAL',
        run: () => jumpToSetting('general', 'defaults.agent_id'),
      },
      {
        group: 'SETTINGS',
        label: 'Local Timezone',
        sub: 'General · defaults.timezone',
        val: d ? d.timezone : '',
        keywords: 'timezone tz clock utc est date region local_date',
        hint: 'DIAL',
        run: () => jumpToSetting('general', 'defaults.timezone'),
      },
      {
        group: 'SETTINGS',
        label: 'Boot Brief Byte Budget',
        sub: 'General · boot.brief_budget_bytes',
        val: d ? `${fmtNum(d.boot_brief_budget_bytes)} B` : '',
        valTone: 'accent',
        keywords: 'budget brief boot bytes tokens context cap cliff 8k 16k 32k',
        hint: 'DIAL',
        run: () => jumpToSetting('general', 'boot.brief_budget_bytes'),
      },
      {
        group: 'SETTINGS',
        label: 'User Aliases',
        sub: 'General · user.aliases',
        val: d ? `${(d.user_aliases || []).length} set` : '',
        keywords: 'user aliases nickname human senpai name',
        hint: 'SETTING',
        run: () => jumpToSetting('general', 'user.aliases'),
      },
      {
        group: 'SETTINGS',
        label: 'Updates & Harness Skill Auto-Sync',
        sub: 'General · updates.check_enabled / auto_sync_harnesses',
        val: d ? onOff(d.updates_check_enabled) : '',
        valTone: d ? onTone(d.updates_check_enabled) : '',
        keywords: 'updates airgap offline github release check interval sync skills plugins',
        hint: 'DIAL',
        run: () => jumpToSetting('general', 'updates.check_enabled'),
      },
      {
        group: 'SETTINGS',
        label: 'Lineage Definitions, Model Aliases & Avatars',
        sub: 'Lineages / Avatars · [aliases], [avatars]',
        keywords: 'lineages agents aliases avatars pfp icon photo picture crop roster',
        hint: 'SECTION',
        run: () => jumpToSetting('lineages', 'LINEAGE DEFINITIONS'),
      },
      {
        group: 'SETTINGS',
        label: 'Create New Lineage Definition',
        sub: 'Lineages / Avatars › + New Lineage',
        keywords: 'new lineage add agent register model alias create',
        hint: 'ACTION',
        run: () => {
          state.lineageCreatorOpen = true;
          jumpToSetting('lineages', 'LINEAGE DEFINITIONS');
        },
      },
      {
        group: 'SETTINGS',
        label: 'Workspace Aliases',
        sub: 'Lineages / Avatars · [workspace_aliases]',
        val: d ? `${(d.workspace_aliases || []).length} rules` : '',
        keywords: 'workspace repo project folder rename map alias',
        hint: 'SETTING',
        run: () => jumpToSetting('lineages', 'workspace_aliases'),
      },
      {
        group: 'SETTINGS',
        label: 'Keyboard Shortcuts & Custom Keybinds',
        sub: 'Keybinds · Local UI Hotkeys',
        val: Object.keys(keybindOverrides).length ? `${Object.keys(keybindOverrides).length} custom` : 'DEFAULT',
        valTone: Object.keys(keybindOverrides).length ? 'accent' : '',
        keywords: 'keybinds shortcuts hotkeys remap rebind keys keyboard',
        hint: 'KEYS',
        run: () => jumpToSetting('keybinds', 'KEYBOARD SHORTCUTS'),
      },
      {
        group: 'SETTINGS',
        label: 'Multi-Harness Orchestrators (T3 Code & Herdr)',
        sub: 'Harnesses / Paths · paths.t3_userdata_dir / extra_transcript_dirs',
        keywords: 'orchestrator t3 code herdr hc userdata statev2 panes extra transcripts',
        hint: 'SECTION',
        run: () => jumpToSetting('paths', 't3_userdata_dir'),
      },
      {
        group: 'SETTINGS',
        label: 'Hermes Agent Ingestion & Profiles',
        sub: 'Harnesses / Paths · paths.hermes_profiles / hermes_sources',
        val: d ? `${(d.paths_hermes_profiles || []).length} profiles` : '',
        keywords: 'hermes profiles sources state.db allowlist leona',
        hint: 'DIAL',
        run: () => jumpToSetting('paths', 'hermes_profiles'),
      },
      {
        group: 'SETTINGS',
        label: 'Direct Harness Transcript & Install Paths',
        sub: 'Harnesses / Paths · [paths]',
        keywords: 'paths directories folders antigravity claude opencode codex grok cursor pi omp',
        hint: 'SECTION',
        run: () => jumpToSetting('paths', 'DIRECT HARNESS'),
      },
      {
        group: 'SETTINGS',
        label: 'Background Transcript Watcher',
        sub: 'Watcher / Embedder · watcher.enabled / interval_secs',
        val: d ? (d.watcher_enabled ? `ON · ${d.watcher_interval_secs}s` : 'OFF') : '',
        valTone: d ? onTone(d.watcher_enabled) : '',
        keywords: 'watcher daemon poll interval auto index transcripts raw',
        hint: 'DIAL',
        run: () => jumpToSetting('watcher', 'watcher.interval_secs'),
      },
      {
        group: 'SETTINGS',
        label: 'ONNX Hardware Execution Provider & Device ID',
        sub: 'Watcher / Embedder · embedder.execution_provider / device_id',
        val: d ? String(d.embedder_execution_provider || 'cpu').toUpperCase() : '',
        valTone: d && d.embedder_execution_provider && d.embedder_execution_provider !== 'cpu' ? 'accent' : '',
        keywords: 'execution provider ep gpu npu coreml metal ane cuda tensorrt rocm directml openvino qnn xnnpack webgpu device_id accelerator',
        hint: 'DIAL',
        run: () => jumpToSetting('watcher', 'embedder.execution_provider'),
      },
      {
        group: 'SETTINGS',
        label: 'ONNX Embedding Model & Hardware Catalog',
        sub: 'Watcher / Embedder · embedder.model',
        val: d ? shortEmbedderModel(d.embedder_model) : '',
        valTone: 'accent',
        keywords: 'onnx embedder model bge arctic download hardware ram gpu semantic vectors dims chunk',
        hint: 'DIAL',
        run: () => jumpToSetting('watcher', 'EMBEDDER'),
      },
      {
        group: 'SETTINGS',
        label: 'HTTP Embedder Endpoint & Reranker',
        sub: 'Watcher / Embedder · embedder.http_url / reranker',
        val: d ? (d.reranker_enabled ? 'RERANK ON' : d.embedder_backend.toUpperCase()) : '',
        keywords: 'http embedder openai ollama llama reranker rrf cross-encoder api endpoint',
        hint: 'DIAL',
        run: () => jumpToSetting('watcher', 'reranker.enabled'),
      },
      {
        group: 'SETTINGS',
        label: 'Idle ONNX Unload (embedder.idle_unload_secs)',
        sub: 'Watcher / Embedder · embedder.idle_unload_secs',
        val: d
          ? (String(d.embedder_backend || 'onnx').toLowerCase() !== 'onnx'
            ? 'N/A'
            : (Number(d.embedder_idle_unload_secs ?? 300) > 0 ? `${Number(d.embedder_idle_unload_secs ?? 300)}s` : 'NEVER'))
          : '',
        valTone: d && String(d.embedder_backend || 'onnx').toLowerCase() === 'onnx' && Number(d.embedder_idle_unload_secs ?? 300) > 0 ? 'on' : '',
        keywords: 'idle_unload_secs idle unload onnx ram diet memory session reclaim',
        hint: 'DIAL',
        run: () => { state.embedderAdvOpen = true; jumpToSetting('watcher', 'embedder.idle_unload_secs'); },
      },
      {
        group: 'SETTINGS',
        label: 'On-Disk Vector Storage & Cache Quantization',
        sub: 'Watcher / Embedder · embedder.storage_quant / search.vector_cache_quant',
        val: d ? `${String(d.embedder_storage_quant || 'auto').toUpperCase()} · ${String(d.vector_cache_quant || 'auto').toUpperCase()}` : '',
        keywords: 'quantization storage_quant int8 i8 f16 fp16 f32 ram disk vector cache search recency decay half life ranking',
        hint: 'DIAL',
        run: () => { state.embedderAdvOpen = true; jumpToSetting('watcher', 'embedder.storage_quant'); },
      },
      {
        group: 'SETTINGS',
        label: 'Plaintext Markdown Mirror & Privacy Scope',
        sub: 'Mirror / Backups · [markdown]',
        val: d ? onOff(d.markdown_enabled) : '',
        valTone: d ? onTone(d.markdown_enabled) : '',
        keywords: 'markdown mirror md obsidian plaintext private episodes self_core facts privacy leak acl',
        hint: 'DIAL',
        run: () => jumpToSetting('backup', 'markdown.enabled'),
      },
      {
        group: 'SETTINGS',
        label: 'Scheduled 3-2-1 Backups, Tiered Retention & Codec',
        sub: 'Mirror / Backups · [backup] keep_full_snapshots / compression',
        val: d ? (d.backup_enabled ? `ON · ${d.backup_interval_hours}h · ${String(d.backup_compression || 'gzip').toUpperCase()}` : 'OFF') : '',
        valTone: d ? onTone(d.backup_enabled) : '',
        keywords: 'backup schedule tiered retention daily weekly slim full snapshots keep_full_snapshots compression zstd gzip pre_migration rollback drives external nvme lacie dest',
        hint: 'DIAL',
        run: () => jumpToSetting('backup', 'backup.keep_full_snapshots'),
      },
      {
        group: 'SETTINGS',
        label: 'Restrict Backup Permissions (0700 / 0600)',
        sub: 'Mirror / Backups · backup.restrict_permissions',
        val: d ? onOff(d.backup_restrict_permissions) : '',
        valTone: d ? onTone(d.backup_restrict_permissions) : '',
        keywords: 'chmod acl permissions 0600 0700 umask security local storage',
        hint: 'DIAL',
        run: () => jumpToSetting('backup', 'backup.restrict_permissions'),
      },
      {
        group: 'SETTINGS',
        label: 'Raw Transcript Replay Mirroring',
        sub: 'Mirror / Backups · backup.include_transcripts',
        val: d ? onOff(d.backup_include_transcripts) : '',
        valTone: d ? (d.backup_include_transcripts ? 'warn' : '') : '',
        keywords: 'transcripts replays raw unredacted logs mirror dr',
        hint: 'DIAL',
        run: () => jumpToSetting('backup', 'backup.include_transcripts'),
      },
      {
        group: 'SETTINGS',
        label: 'Offsite Git Vault Sync, Push & Commit Limit',
        sub: 'Mirror / Backups · backup.vault_dir / vault_push / vault_keep_commits',
        val: d && d.backup_vault_dir ? `${d.backup_vault_push ? 'PUSH ON' : 'LOCAL'} · ${d.backup_vault_keep_commits ?? 3}c` : 'UNSET',
        valTone: d && d.backup_vault_dir ? 'warn' : '',
        keywords: 'vault git github offsite remote push private repo replays vault_keep_commits history gc compact',
        hint: 'DIAL',
        run: () => jumpToSetting('backup', 'backup.vault_keep_commits'),
      },
      {
        group: 'SETTINGS',
        label: 'Keyed HMAC-SHA256 Integrity Key',
        sub: 'Security / Network · integrity.key_file',
        val: d ? (d.integrity_hmac_configured ? 'HMAC' : 'SHA256') : '',
        valTone: d && d.integrity_hmac_configured ? 'on' : '',
        keywords: 'hmac integrity key seal cryptographic tamper security sha256',
        hint: 'DIAL',
        run: () => jumpToSetting('security', 'integrity.key_file'),
      },
      {
        group: 'SETTINGS',
        label: 'Shared Core Stewards & Rewrite Guard',
        sub: 'Security / Network · core.shared_writers / confirm_major_rewrites',
        val: d ? ((d.core_shared_writers || []).length ? `${d.core_shared_writers.length} STEWARDS` : 'ALL LINEAGES') : '',
        valTone: d && (d.core_shared_writers || []).length ? 'accent' : '',
        keywords: 'core shared_writers stewards group user confirm_major_rewrites overwrite rewrite guard protection',
        hint: 'DIAL',
        run: () => jumpToSetting('security', 'core.shared_writers'),
      },
      {
        group: 'SETTINGS',
        label: 'Streamable HTTP MCP Server & CORS Origins',
        sub: 'Security / Network · [http]',
        val: d ? (d.http_enabled ? d.http_bind : 'OFF') : '',
        valTone: d && d.http_enabled ? 'warn' : '',
        keywords: 'http remote server bind port tailscale wireguard cors allowed_origins network lan token',
        hint: 'DIAL',
        run: () => jumpToSetting('security', 'http.enabled'),
      },
      {
        group: 'SETTINGS',
        label: 'Sleep Consolidation Schedule & Agent Permissions',
        sub: '04 Dreaming · [sleep] & [[sleep.agents]]',
        val: d ? (d.sleep_enabled ? `ON · ${d.sleep_interval_hours}h` : 'OFF') : '',
        valTone: d ? onTone(d.sleep_enabled) : '',
        keywords: 'sleep dreaming consolidation tool_policy kiroku_only read_only autonomous sandbox sandbox_dir shared_workspace two pass agenda workdir dream logs soft hard timeout grace limit',
        hint: 'DREAM',
        run: () => jumpToDreaming('sleep'),
      },
      {
        group: 'SETTINGS',
        label: 'Research Rigor Mode & Scoped Categories',
        sub: '04 Dreaming · [rigor] (off / advisory / strict)',
        val: d ? String(d.rigor_mode || 'off').toUpperCase() : '',
        valTone: d && d.rigor_mode !== 'off' ? 'accent' : '',
        keywords: 'rigor epistemic mode off advisory strict schema v5 categories projects soul boundary eureka drift',
        hint: 'DREAM',
        run: () => jumpToDreaming('rigor.mode'),
      },
    ];
    return items;
  }

  let settingsSearchRows = [];
  let settingsSearchIdx = 0;

  function highlightSettingsSearch(idx) {
    settingsSearchIdx = idx;
    settingsSearchRows.forEach((r, i) => {
      r.classList.toggle('active', i === idx);
      r.setAttribute('aria-selected', String(i === idx));
    });
  }

  function renderSettingsSearch(q) {
    const raw = (q || '').trim();
    const tree = $('settings-nav-tree');
    const host = $('settings-search-results');
    const clearBtn = $('btn-settings-search-clear');
    if (!tree || !host) return;
    if (clearBtn) clearBtn.classList.toggle('hidden', !raw);
    if (!raw) {
      tree.classList.remove('hidden');
      host.classList.add('hidden');
      clear(host);
      settingsSearchRows = [];
      return;
    }
    tree.classList.add('hidden');
    host.classList.remove('hidden');
    clear(host);

    const rawLow = raw.toLowerCase();
    const words = rawLow.split(/\s+/).filter(Boolean);
    const catalog = [
      ...dynamicCommandsFor(raw).filter((c) => c.hint === 'STAGE' || c.hint === 'AVATAR'),
      ...buildSettingsCatalog(),
      ...KEYBIND_DEFS.map((kb) => ({
        group: 'KEYBINDS',
        label: `Keybind: ${kb.label}`,
        sub: `Keybinds · ${kb.desc}`,
        val: formatKeybind(getKeybind(kb.id)),
        keywords: `keybind shortcut hotkey remap ${kb.id} ${kb.label} ${kb.desc}`,
        hint: 'KEYS',
        run: () => jumpToSetting('keybinds', kb.label),
      })),
      ...(((state.overview && state.overview.lineages) || []).map((l) => {
        const disp = displayNameFor(l.agent_id);
        return {
          group: 'LINEAGES',
          label: `Lineage & Avatar: ${disp}`,
          sub: 'Lineages / Avatars · Aliases & 1:1 Cropper',
          keywords: `lineage agent avatar pfp alias ${l.agent_id} ${disp}`,
          hint: 'AGENT',
          run: () => jumpToSetting('lineages', l.agent_id),
        };
      })),
    ];

    const scored = [];
    catalog.forEach((item) => {
      const sc = scoreCommand(item, words, rawLow);
      if (sc > 0) scored.push({ item, score: sc });
    });
    scored.sort((a, b) => b.score - a.score);
    const matches = scored.slice(0, 18).map((s) => s.item);

    settingsSearchRows = matches.map((c, idx) => {
      const btn = el('button', 'set-search-item');
      btn.type = 'button';
      btn.setAttribute('role', 'option');
      const top = el('div', 'set-search-top');
      const lbl = el('span', 'set-search-lbl');
      appendHighlightedText(lbl, c.label, words);
      top.appendChild(lbl);
      if (c.val) top.appendChild(el('span', `cmdk-val${c.valTone ? ` ${c.valTone}` : ''}`, c.val));
      const sub = el('div', 'set-search-sub');
      appendHighlightedText(sub, c.sub || '', words);
      btn.append(top, sub);
      btn.addEventListener('mousemove', () => { if (settingsSearchIdx !== idx) highlightSettingsSearch(idx); });
      btn.addEventListener('click', () => {
        $('settings-search').value = '';
        renderSettingsSearch('');
        c.run();
      });
      host.appendChild(btn);
      return btn;
    });

    if (!settingsSearchRows.length) {
      host.appendChild(el('div', 'empty-state', 'No matching setting.'));
    }
    highlightSettingsSearch(0);
    host.scrollTop = 0;
  }

  function syncSettingsNavBadges() {
    const diffs = state.configOriginal && state.configDraft ? computeConfigDiffs() : [];
    const dirtySecs = new Set();
    diffs.forEach(([k]) => {
      if (k.startsWith('[defaults]') || k.startsWith('[boot]') || k.startsWith('[user]') || k.startsWith('[updates]')) dirtySecs.add('general');
      else if (k.startsWith('[aliases]') || k.startsWith('[avatars]') || k.startsWith('[workspace_aliases]')) dirtySecs.add('lineages');
      else if (k.startsWith('[paths]')) dirtySecs.add('paths');
      else if (k.startsWith('[watcher]') || k.startsWith('[embedder]') || k.startsWith('[reranker]') || k.startsWith('[search]')) dirtySecs.add('watcher');
      else if (k.startsWith('[markdown]') || k.startsWith('[backup]')) dirtySecs.add('backup');
      else if (k.startsWith('[integrity]') || k.startsWith('[core]') || k.startsWith('[http]')) dirtySecs.add('security');
    });
    document.querySelectorAll('[data-dirty-sec]').forEach((dot) => {
      dot.classList.toggle('hidden', !dirtySecs.has(dot.dataset.dirtySec));
    });
    const kbCnt = Object.keys(keybindOverrides).length;
    const kbBadge = $('set-nav-keybind-cnt');
    if (kbBadge) {
      kbBadge.textContent = String(kbCnt);
      kbBadge.classList.toggle('hidden', kbCnt === 0);
    }
  }

  function commandItems() {
    const online = Boolean(state.ops && state.ops.daemon_socket_present);
    const missingEmb = (!isEmbedderFtsOnly() && state.indexProgress && state.indexProgress.missing_items) || 0;

    const items = [
      // NAVIGATION
      { group: 'NAVIGATION', label: 'Chronicle', sub: '01 · Episodes, chapters & raw transcripts', keywords: 'home feed timeline episodes log', hint: formatKeybind(getKeybind('view_chronicle')), run: () => switchView('chronicle') },
      { group: 'NAVIGATION', label: 'Causal Graph', sub: '02 · 2D/3D episode & evidence genealogy', keywords: 'graph nodes links network nebula 2d 3d', hint: formatKeybind(getKeybind('view_graph')), run: () => switchView('graph') },
      { group: 'NAVIGATION', label: 'Memory & Facts', sub: '03 · Tier 1 core memory & Tier 3 bi-temporal ledger', keywords: 'core facts self_core group_core user profile', hint: formatKeybind(getKeybind('view_memory')), run: () => switchView('memory') },
      { group: 'NAVIGATION', label: 'Dreaming · Sleep, Permissions & Rigor', sub: '04 · Autonomous sleep cycles, tool sandboxes & schema v5 rigor', keywords: 'sleep dream rigor epistemic permissions agenda', hint: formatKeybind(getKeybind('view_dreaming')), run: () => switchView('dreaming') },
      { group: 'NAVIGATION', label: 'Ops · Seal Heads & MCP Wiring', sub: '05 · Daemon telemetry, integrity chains & harness configs', keywords: 'ops daemon mcp verify doctor backup harness', hint: formatKeybind(getKeybind('view_ops')), run: () => switchView('ops') },
      { group: 'NAVIGATION', label: 'Settings · config.toml', sub: '06 · Atomic TOML editor with live diff', keywords: 'config settings preferences toml options', hint: formatKeybind(getKeybind('view_settings')), run: () => switchView('settings') },
      { group: 'NAVIGATION', label: 'Search All Memory', sub: 'Search episodes, chapters, facts, core & raw turns', keywords: 'find query global search lookup', hint: formatKeybind(getKeybind('spotlight')), run: () => openSpotlight() },
      { group: 'NAVIGATION', label: 'Show Episodes Feed', sub: '01 Chronicle › Episodes', keywords: 'episodes memories feed', hint: 'FEED', run: () => { switchView('chronicle'); setFeedMode('episodes'); } },
      { group: 'NAVIGATION', label: 'Show Chapters & Eras Feed', sub: '01 Chronicle › Chapters', keywords: 'chapters eras arcs consolidated summaries', hint: 'FEED', run: () => { switchView('chronicle'); setFeedMode('chapters'); } },
      { group: 'NAVIGATION', label: 'Show Raw Transcripts Feed', sub: '01 Chronicle › Raw Index', keywords: 'raw transcripts chat history logs sessions', hint: 'FEED', run: () => { switchView('chronicle'); setFeedMode('raw'); } },

      // QUICK ACTIONS
      { group: 'ACTIONS', label: 'Setup & Historical Backpropagation Wizard', sub: 'Guided setup, custom harnesses & transcript backfill', keywords: 'onboarding init bootstrap install backfill import', hint: 'SETUP', run: () => openSetupWizard() },
      { group: 'ACTIONS', label: 'Run Sleep Consolidation Now', sub: '04 Dreaming · Execute due sleep cycle', keywords: 'sleep dream consolidate reflect trigger', hint: 'SLEEP', run: () => { switchView('dreaming'); runSleepNow(null, false); } },
      { group: 'ACTIONS', label: 'Run Sleep Dry Run', sub: '04 Dreaming · Preview due lineages without spawning models', keywords: 'sleep dry run preview simulate', hint: 'SLEEP', run: () => { switchView('dreaming'); runSleepNow(null, true); } },
      { group: 'ACTIONS', label: online ? 'Daemon: Restart' : 'Daemon: Start', sub: 'Shared background server & live socket', val: online ? 'ONLINE' : 'OFFLINE', valTone: online ? 'on' : 'warn', keywords: 'server daemon start restart boot', hint: 'DAEMON', run: () => runDaemonControl(online ? 'restart' : 'start') },
      { group: 'ACTIONS', label: 'Daemon: Stop', sub: 'Gracefully drain & shut down shared daemon', keywords: 'server daemon stop halt kill', hint: 'DAEMON', run: () => runDaemonControl('stop') },
      { group: 'ACTIONS', label: 'Run Kiroku Doctor Diagnostic', sub: '05 Ops · Health, backups, embeddings & integrity check', keywords: 'doctor health check diagnostic audit repair', hint: 'OPS', run: () => { switchView('ops'); runDoctor(); } },
      { group: 'ACTIONS', label: 'Verify Cryptographic Integrity Chain', sub: '05 Ops · Check SHA-256 / HMAC chains & forensic diffs', keywords: 'verify seal hash tamper forensic chain audit', hint: 'VERIFY', run: () => { switchView('ops'); runChainVerify({ skipRaw: true }); } },
      { group: 'ACTIONS', label: 'Run WAL-Safe Backup Now', sub: '05 Ops · Snapshot chronicle.db, replays & vault', keywords: 'backup snapshot archive export vault', hint: 'BACKUP', run: () => runBackupNow() },
      { group: 'ACTIONS', label: 'Sync Plaintext Markdown Mirror Now', sub: 'Regenerate & prune <data_dir>/markdown/ per [markdown] policy', keywords: 'markdown sync md prune obsidian mirror', hint: 'SYNC', run: () => runSyncMarkdownNow() },
      ...(missingEmb > 0 ? [{
        group: 'ACTIONS',
        label: `Embed Missing Items (${fmtNum(missingEmb)} remaining)`,
        sub: 'Run kiroku embed-missing across all scopes',
        val: `${fmtNum(missingEmb)} LEFT`,
        valTone: 'warn',
        keywords: 'embed missing vectors onnx index semantic reembed',
        hint: 'EMBED',
        run: () => triggerEmbedMissing(),
      }] : []),
      { group: 'ACTIONS', label: 'Check for App Updates', sub: 'Compare running build against GitHub Releases', keywords: 'update upgrade version release changelog', hint: 'UPDATE', run: () => checkAppUpdateAndOpen(true) },
      { group: 'ACTIONS', label: 'Run Post-Update Verification', sub: 'Daemon restart, doctor, verify & harness sync', keywords: 'post update reconcile upgrade verify', hint: 'UPDATE', run: () => openPostUpdateModal(true) },
      { group: 'ACTIONS', label: `Cycle UI Theme (${state.themePref.toUpperCase()})`, sub: 'Appearance · System Sync / Gunmetal Dark / Archival Paper Light', val: state.themePref.toUpperCase(), keywords: 'theme dark light system sync paper gunmetal appearance color', hint: 'THEME', run: toggleTheme },
      { group: 'ACTIONS', label: `Graph: Switch to ${state.graph3dMode ? '2D' : '3D'}`, sub: '02 Graph · Toggle 2D focus vs 3D orbital view', val: state.graph3dMode ? '3D' : '2D', keywords: 'graph 2d 3d dimension nebula orbit', hint: 'GRAPH', run: () => { switchView('graph'); state._setGraphDim(!state.graph3dMode); } },
      { group: 'ACTIONS', label: 'Graph: Toggle Evidence Layer', sub: '02 Graph · Show/hide Schema v5 evidence genealogy edges', keywords: 'evidence rigor genealogy contradictions supersedes', hint: 'GRAPH', run: () => { switchView('graph'); $('btn-evidence-mode').click(); } },
      { group: 'ACTIONS', label: 'Refresh Snapshot', sub: 'Reload database, config & daemon telemetry', keywords: 'reload refresh sync', hint: 'DATA', run: refreshAll },
      { group: 'ACTIONS', label: 'Replay Startup Sequence', sub: 'Play the 3D cyber-mil boot animation', keywords: 'intro splash boot animation 3d', hint: 'INTRO', run: replayBootSplash },
      { group: 'ACTIONS', label: 'Open Daemon Tray Popover', sub: 'Quick status for watcher, sleep, backups & pending cues', keywords: 'tray status menu popover workers', hint: 'TRAY', run: () => $('tray-popover').classList.remove('hidden') },

      // SHARED DEEP SETTINGS CATALOG
      ...buildSettingsCatalog(),
    ];

    // Harnesses
    ((state.ops && state.ops.harnesses) || []).forEach((h) => {
      const b = h.wired_brief_budget || h.default_brief_budget;
      items.push({
        group: 'HARNESSES',
        label: `Harness: ${h.name}`,
        sub: `05 Ops & MCP · ${h.config_path}`,
        val: h.mcp_wired ? `WIRED · ${Math.round(b / 1024)}K` : (h.detected ? 'DETECTED' : 'ABSENT'),
        valTone: h.mcp_wired ? 'on' : '',
        keywords: `harness mcp wire install config budget ${h.slug} ${h.name}`,
        hint: 'MCP',
        run: () => jumpToHarness(h.slug),
      });
    });

    // Dev-only splash permutation inspector (dev channel only; compiled out of release/beta/nightly)
    if (state.buildInfo && (state.buildInfo.debug_tools || state.buildInfo.channel === 'dev')) {
      items.push({
        group: 'DEV TOOLS',
        label: 'Preview Splash States',
        sub: 'Dev-only · Inspect all 8 startup splash permutations live',
        keywords: 'dev preview splash startup boot cold upgrade sync config error onboarding',
        hint: 'DEV',
        run: () => { if (typeof state._openSplashPreview === 'function') state._openSplashPreview(); },
      });
    }

    // Dev-only preview commands (compiled out of release / beta / nightly via debug_tools)
    if (isDebugToolsEnabled()) {
      items.push({
        group: 'DEV TOOLS',
        label: 'Preview Update Available Modal',
        sub: 'Dev-only · Inspect UPDATE AVAILABLE changelog & install footer',
        keywords: 'dev preview update modal changelog',
        hint: 'DEV',
        run: () => previewUpdateModal(),
      });
      items.push({
        group: 'DEV TOOLS',
        label: `${state.previewIndexing ? 'Disable' : 'Preview'} Indexing Progress Meter`,
        sub: 'Dev-only · Simulate active 64.9% live embedding animation',
        val: state.previewIndexing ? 'ACTIVE' : 'OFF',
        valTone: state.previewIndexing ? 'accent' : '',
        keywords: 'dev preview indexing embedding progress meter bar',
        hint: 'DEV',
        run: () => {
          state.previewIndexing = !state.previewIndexing;
          renderIndexProgress();
        },
      });
      items.push({
        group: 'DEV TOOLS',
        label: 'Preview Re-Embed Memories Modal',
        sub: 'Dev-only · Inspect Confirm / Live Progress / Complete modal states',
        keywords: 'dev preview reembed re-embed modal progress embedder memories',
        hint: 'DEV',
        run: () => {
          openReembedModal(
            [
              ['Model', 'BAAI/bge-base-en-v1.5', 'Snowflake/snowflake-arctic-embed-m-v2.0'],
              ['Dimensions', '768D', '256D'],
            ],
            true
          );
          state.reembedModal.isPreview = true;
          renderReembedModal();
        },
      });
      items.push({
        group: 'DEV TOOLS',
        label: `Preview Menu Bar & Dock Dot (${state.previewBadge ? state.previewBadge.toUpperCase() : 'OFF'})`,
        sub: 'Dev-only · Cycle Update (cyan) / Alert (amber) / Off notification dot',
        val: state.previewBadge ? state.previewBadge.toUpperCase() : 'OFF',
        valTone: state.previewBadge ? 'accent' : '',
        keywords: 'dev preview badge dot notification dock menubar tray update alert',
        hint: 'DEV',
        run: () => {
          state.previewBadge = state.previewBadge === null ? 'update' : state.previewBadge === 'update' ? 'alert' : null;
          syncSystemBadge(true);
          if (state.view === 'settings' && state.settingsSection === 'general') renderSettingsPanel();
          showToast(`Notification dot preview: ${state.previewBadge || 'live'}`);
        },
      });
    }

    // Lineages: Filter Chronicle, Open Core Memory, and Change/Crop Avatar
    if (state.selectedAuthor) {
      items.push({
        group: 'LINEAGES',
        label: `Clear Lineage Filter (${state.selectedAuthor.toUpperCase()})`,
        sub: '01 Chronicle · Show all lineages',
        keywords: 'clear reset all filter lineage',
        hint: 'FILTER',
        run: () => { switchView('chronicle'); setAuthorFilter(null); },
      });
    }
    ((state.overview && state.overview.lineages) || []).forEach((l) => {
      const disp = displayNameFor(l.agent_id);
      const idTag = disp.toLowerCase() !== l.agent_id.toLowerCase() ? ` (${l.agent_id})` : '';
      items.push({
        group: 'LINEAGES',
        label: `Filter Chronicle: ${disp}${idTag}`,
        sub: `01 Chronicle · ${fmtNum(l.episodes)} ${l.episodes === 1 ? 'episode' : 'episodes'}`,
        val: `${fmtNum(l.episodes)} EP`,
        keywords: `filter lineage agent episodes ${l.agent_id} ${disp}`,
        hint: 'FILTER',
        run: () => { switchView('chronicle'); setAuthorFilter(l.agent_id); },
      });
      items.push({
        group: 'LINEAGES',
        label: `Core Memory: ${disp}${idTag}`,
        sub: '03 Memory & Facts · Tier 1 self_core',
        keywords: `core memory self_core profile identity ${l.agent_id} ${disp}`,
        hint: 'CORE',
        run: () => { state.selectedScope = l.agent_id; switchView('memory'); },
      });
      items.push({
        group: 'LINEAGES',
        label: `Change & Crop Avatar: ${disp}${idTag}`,
        sub: 'Lineages / Avatars · 1:1 Square Editor',
        keywords: `avatar pfp icon photo image crop picture ${l.agent_id} ${disp}`,
        hint: 'AVATAR',
        run: () => { jumpToSetting('lineages', l.agent_id); openAvatarPicker(l.agent_id); },
      });
    });

    return items;
  }

  let cmdkRows = [];
  let cmdkIdx = 0;
  let cmdkReturnFocus = null;
  const cmdkOpen = () => !$('cmdk-backdrop').classList.contains('hidden');

  function openCmdk() {
    closeSpotlight();
    closeActiveDropdown();
    $('tray-popover').classList.add('hidden');
    cmdkReturnFocus = document.activeElement;
    $('cmdk-backdrop').classList.remove('hidden');
    $('cmdk-input').value = '';
    renderCmdk('');
    $('cmdk-input').focus();
  }
  function closeCmdk() {
    if (!cmdkOpen()) return;
    $('cmdk-backdrop').classList.add('hidden');
    $('cmdk-input').blur();
    if (cmdkReturnFocus && cmdkReturnFocus.isConnected && cmdkReturnFocus !== document.body) cmdkReturnFocus.focus();
  }
  function highlightCmdk(idx) {
    cmdkIdx = idx;
    cmdkRows.forEach((r, i) => { r.classList.toggle('active', i === idx); r.setAttribute('aria-selected', String(i === idx)); });
    if (cmdkRows[idx]) $('cmdk-input').setAttribute('aria-activedescendant', cmdkRows[idx].id);
  }

  const SEMANTIC_SYNONYMS = {
    pfp: ['avatar', 'crop'],
    picture: ['avatar', 'crop'],
    photo: ['avatar', 'crop'],
    portrait: ['avatar', 'crop'],
    face: ['avatar'],
    icon: ['avatar'],
    hotkeys: ['keybind', 'shortcut'],
    hotkey: ['keybind', 'shortcut'],
    shortcuts: ['keybind'],
    shortcut: ['keybind'],
    bindings: ['keybind'],
    binding: ['keybind'],
    remap: ['keybind', 'alias'],
    rebind: ['keybind'],
    clock: ['timezone'],
    time: ['timezone', 'interval'],
    date: ['timezone'],
    utc: ['timezone'],
    est: ['timezone'],
    pst: ['timezone'],
    gmt: ['timezone'],
    appearance: ['theme'],
    color: ['theme'],
    colour: ['theme'],
    skin: ['theme'],
    obsidian: ['markdown'],
    notes: ['markdown'],
    export: ['markdown', 'backup'],
    md: ['markdown'],
    crypto: ['hmac', 'integrity'],
    tamper: ['integrity', 'hmac', 'verify'],
    sign: ['hmac', 'integrity'],
    signing: ['hmac', 'integrity'],
    hash: ['integrity', 'sha256'],
    tailscale: ['http'],
    wireguard: ['http'],
    lan: ['http'],
    remote: ['http', 'vault'],
    port: ['http', 'bind'],
    cors: ['http', 'allowed_origins'],
    drive: ['backup', 'dest'],
    drives: ['backup', 'dest'],
    usb: ['backup', 'dest'],
    disk: ['backup', 'dest'],
    volume: ['backup', 'dest'],
    snapshot: ['backup'],
    archive: ['backup'],
    offline: ['updates', 'airgap'],
    airgap: ['updates'],
    upgrade: ['update'],
    version: ['update'],
    dream: ['sleep', 'dreaming'],
    overnight: ['sleep'],
    reflect: ['sleep'],
    consolidate: ['sleep'],
    cron: ['sleep', 'backup'],
    schedule: ['sleep', 'backup'],
    sandbox: ['sleep', 'permissions'],
    permissions: ['sleep', 'restrict_permissions'],
    chmod: ['restrict_permissions'],
    umask: ['restrict_permissions'],
    epistemic: ['rigor'],
    scientific: ['rigor'],
    claims: ['rigor'],
    evidence: ['rigor'],
    contradictions: ['rigor'],
    onnx: ['embedder'],
    vector: ['embedder', 'vector_cache_quant'],
    vectors: ['embedder', 'vector_cache_quant'],
    semantic: ['embedder', 'search'],
    bge: ['embedder'],
    nomic: ['embedder'],
    rerank: ['reranker'],
    tokens: ['budget'],
    context: ['budget'],
    cap: ['budget'],
    cliff: ['budget'],
    agent: ['lineage', 'agents'],
    agents: ['lineage', 'agents'],
    persona: ['lineage'],
    identity: ['lineage'],
    roster: ['lineage'],
    folder: ['paths'],
    folders: ['paths'],
    dir: ['paths'],
    directory: ['paths'],
    install: ['paths', 'harness'],
    menubar: ['tray', 'icon'],
    tray: ['icon', 'menubar'],
    dock: ['badge', 'dot'],
    badge: ['dot', 'icon'],
    autostart: ['launch', 'login'],
    login: ['launch', 'autostart'],
    startup: ['launch', 'autostart'],
    boot: ['launch', 'budget'],
    server: ['daemon', 'http'],
    service: ['daemon'],
    socket: ['daemon'],
  };

  function damerauDist(a, b, maxD) {
    const la = a.length;
    const lb = b.length;
    if (Math.abs(la - lb) > maxD) return maxD + 1;
    const dp = Array.from({ length: la + 1 }, () => new Array(lb + 1).fill(0));
    for (let i = 0; i <= la; i++) dp[i][0] = i;
    for (let j = 0; j <= lb; j++) dp[0][j] = j;
    for (let i = 1; i <= la; i++) {
      let rowMin = maxD + 1;
      for (let j = 1; j <= lb; j++) {
        const cost = a[i - 1] === b[j - 1] ? 0 : 1;
        let v = Math.min(dp[i - 1][j] + 1, dp[i][j - 1] + 1, dp[i - 1][j - 1] + cost);
        if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
          v = Math.min(v, dp[i - 2][j - 2] + 1);
        }
        dp[i][j] = v;
        if (v < rowMin) rowMin = v;
      }
      if (rowMin > maxD) return maxD + 1;
    }
    return dp[la][lb];
  }

  function tokenizeField(s) {
    return (s || '').toLowerCase().split(/[\s·›:/_,()[\].\-&]+/).filter(Boolean);
  }

  function scoreSingleToken(w, lbl, sub, kw, val, hint, lblToks, kwToks, allToks, acronym) {
    if (lbl.startsWith(w)) return 62;
    const esc = w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    if (new RegExp(`(^|[\\s·›:/_()-])${esc}`).test(lbl)) return 52;
    if (lblToks.includes(w)) return 50;
    if (kwToks.includes(w)) return 46;
    if (lbl.includes(w)) return 38;
    if (kwToks.some((t) => t.startsWith(w))) return 34;
    if (sub.includes(w) || val.includes(w) || hint.includes(w)) return 26;
    if (kw.includes(w)) return 24;

    // Semantic synonym expansion (e.g., pfp -> avatar, obsidian -> markdown, tailscale -> http)
    const syns = SEMANTIC_SYNONYMS[w];
    if (syns) {
      for (const s of syns) {
        if (lblToks.includes(s) || kwToks.includes(s) || lbl.includes(s) || kw.includes(s)) return 28;
      }
    }

    // Word-initial acronym on label (e.g., "bbb" -> Boot Brief Budget)
    if (w.length >= 2 && w.length <= 5 && acronym.startsWith(w)) return 20;

    // Tight typo tolerance on individual tokens only (never across concatenated sentences!)
    if (w.length >= 4) {
      const maxD = w.length >= 7 ? 2 : 1;
      for (const tok of allToks) {
        if (tok.length < 4) continue;
        const d = damerauDist(w, tok, maxD);
        if (d <= maxD) return d === 1 ? 18 : 12;
      }
    }
    return 0;
  }

  function scoreCommand(item, words, rawLow) {
    if (item.priority) return item.priority;
    if (!words.length) return 10;
    const lbl = (item.label || '').toLowerCase();
    const sub = (item.sub || '').toLowerCase();
    const kw = (item.keywords || '').toLowerCase();
    const val = (item.val || '').toLowerCase();
    const hint = (item.hint || '').toLowerCase();
    const lblToks = tokenizeField(lbl);
    const kwToks = tokenizeField(kw);
    const allToks = [...new Set([...lblToks, ...kwToks, ...tokenizeField(sub), ...tokenizeField(val)])];
    const acronym = lblToks.map((t) => t[0]).join('');

    let score = 0;
    if (lbl.startsWith(rawLow)) score += 120;
    else if (lbl.includes(rawLow)) score += 90;

    for (const w of words) {
      let ws = scoreSingleToken(w, lbl, sub, kw, val, hint, lblToks, kwToks, allToks, acronym);
      // Compound token (e.g., "neon-chan" or "self_core"): match only if EVERY sub-part matches cleanly
      if (ws === 0 && /[-_/.:]/.test(w)) {
        const parts = w.split(/[-_/.:]+/).filter(Boolean);
        if (parts.length > 1) {
          let sum = 0;
          let allOk = true;
          for (const p of parts) {
            const ps = scoreSingleToken(p, lbl, sub, kw, val, hint, lblToks, kwToks, allToks, acronym);
            if (ps === 0) { allOk = false; break; }
            sum += ps;
          }
          if (allOk) ws = Math.round(sum / parts.length);
        }
      }
      if (ws === 0) return 0;
      score += ws;
    }
    return score;
  }

  function appendHighlightedText(parent, text, words) {
    if (!words.length || !text) { parent.textContent = text || ''; return; }
    const safe = words.filter((w) => w.length >= 2).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
    if (!safe.length) { parent.textContent = text; return; }
    const re = new RegExp(`(${safe.join('|')})`, 'ig');
    const parts = String(text).split(re);
    parts.forEach((p, idx) => {
      if (!p) return;
      if (idx % 2 === 1) parent.appendChild(el('mark', 'hl', p));
      else parent.appendChild(document.createTextNode(p));
    });
  }

  function renderCmdk(q) {
    const host = $('cmdk-list');
    const clearBtn = $('btn-cmdk-clear');
    if (clearBtn) clearBtn.classList.toggle('hidden', !q);
    clear(host);

    const raw = (q || '').trim();
    const rawLow = raw.toLowerCase();
    const words = rawLow.split(/\s+/).filter(Boolean);
    const dynamic = dynamicCommandsFor(raw);
    const base = commandItems();

    let matches;
    if (!words.length) {
      // Curated overview when empty: Navigation, top Actions, key Settings, and Lineages
      matches = base;
    } else {
      const scored = [];
      dynamic.forEach((item) => scored.push({ item, score: item.priority || 160 }));
      base.forEach((item) => {
        const sc = scoreCommand(item, words, rawLow);
        if (sc > 0) scored.push({ item, score: sc });
      });
      scored.sort((a, b) => b.score - a.score);
      matches = scored.map((s) => s.item);
      // Always offer seamless handoff to Global Memory Search at bottom when typing
      matches.push({
        group: 'MEMORY SEARCH',
        label: `Search All Memory for "${raw}"`,
        sub: 'Search across episodes, chapters, facts, core & raw turns',
        hint: 'SEARCH /',
        run: () => openSpotlight(raw),
      });
    }

    const countEl = $('cmdk-count');
    if (countEl) countEl.textContent = `${matches.length} ${matches.length === 1 ? 'COMMAND' : 'COMMANDS'}`;

    cmdkRows = [];
    let lastGroup = null;
    matches.forEach((c) => {
      if (!words.length && c.group && c.group !== lastGroup) {
        lastGroup = c.group;
        host.appendChild(el('div', 'cmdk-group', c.group));
      } else if (words.length && c.group === 'DIRECT DIAL' && lastGroup !== 'DIRECT DIAL') {
        lastGroup = 'DIRECT DIAL';
        host.appendChild(el('div', 'cmdk-group', 'DIRECT VALUE / DIAL'));
      } else if (words.length && c.group !== 'DIRECT DIAL' && lastGroup === 'DIRECT DIAL') {
        lastGroup = 'MATCHES';
        host.appendChild(el('div', 'cmdk-group', 'MATCHING COMMANDS & SETTINGS'));
      }

      const idx = cmdkRows.length;
      const row = el('div', 'cmdk-item');
      row.id = `cmdk-opt-${idx}`;
      row.setAttribute('role', 'option');

      const main = el('div', 'cmdk-item-main');
      const lbl = el('div', 'cmdk-item-label');
      appendHighlightedText(lbl, c.label, words);
      main.appendChild(lbl);
      if (c.sub) {
        const sub = el('div', 'cmdk-item-sub');
        appendHighlightedText(sub, c.sub, words);
        main.appendChild(sub);
      }

      const right = el('div', 'cmdk-item-right');
      if (c.val) right.appendChild(el('span', `cmdk-val${c.valTone ? ` ${c.valTone}` : ''}`, c.val));
      right.appendChild(el('span', 'kbd-hint', c.hint));

      row.append(main, right);
      row.addEventListener('mousemove', () => { if (cmdkIdx !== idx) highlightCmdk(idx); });
      row.addEventListener('click', (e) => { e.stopPropagation(); closeCmdk(); c.run(); });
      host.appendChild(row);
      cmdkRows.push(row);
    });
    if (!cmdkRows.length) host.appendChild(el('div', 'empty-state', 'No matching command.'));
    highlightCmdk(0);
    host.scrollTop = 0;
  }

  // ---- EMBEDDING / INDEXING PROGRESS METER ----
  let indexPollTimer = null;
  let indexPollInFlight = false;

  function shortEmbedderModel(model) {
    if (!model) return '';
    const parts = String(model).split('/');
    return parts[parts.length - 1] || String(model);
  }

  function fmtIndexPercent(pct, missing) {
    const clamped = Math.max(0, Math.min(100, Number(pct || 0)));
    if (missing > 0 && clamped >= 99.95) return '99.9%';
    if (clamped >= 10) return `${clamped.toFixed(1)}%`;
    return `${clamped.toFixed(1)}%`;
  }

  function setLocalIndexing(label, indeterminate = true) {
    state.localIndexing = label ? { label, indeterminate: Boolean(indeterminate) } : null;
    renderIndexProgress();
    syncIndexPoller();
  }

  function isEmbedderFtsOnly(p = state.indexProgress) {
    if (p) {
      if (p.embeddings_enabled === false) return true;
      const backend = String(p.backend || p.embedder_provider || '').trim().toLowerCase();
      if (backend === 'none' || backend === 'fts' || backend === 'fts5') return true;
      const model = String(p.model || '').trim().toLowerCase();
      if (backend !== 'http' && (!model || model === 'none')) return true;
    }
    const cfg = state.configOriginal;
    if (cfg && cfg.exists) {
      const cfgBackend = String(cfg.embedder_backend || cfg.embedder_provider || 'onnx').trim().toLowerCase();
      if (cfgBackend === 'none') return true;
      const cfgModel = String(cfg.embedder_model || '').trim().toLowerCase();
      if (cfgBackend === 'onnx' && (!cfgModel || cfgModel === 'none')) return true;
    }
    return false;
  }

  function effectiveIndexProgress() {
    if (state.previewIndexing && isDebugToolsEnabled()) {
      return {
        active: true,
        live: true,
        indeterminate: false,
        label: 'EMBEDDING',
        model: 'bge-base-en-v1.5',
        embedded: 14820,
        total: 22825,
        missing: 8005,
        percent: (14820 / 22825) * 100,
        deltas: ['EP 12', 'FACT 4', 'RAW 7,989'],
      };
    }
    const p = state.indexProgress;
    const local = state.localIndexing;
    if (!local && isEmbedderFtsOnly(p)) return null;
    if (!local && (!p || !p.active)) return null;

    const total = p ? Number(p.total_items || 0) : 0;
    const embedded = p ? Number(p.embedded_items || 0) : 0;
    const missing = p ? Number(p.missing_items || 0) : 0;
    const lockActive = Boolean(p && p.embed_lock_active);
    const live = Boolean(local || lockActive);
    const indeterminate = Boolean(local && local.indeterminate && missing === 0);
    const percent = indeterminate ? 34 : (p ? Number(p.percent || 0) : 0);
    const label = local
      ? local.label
      : lockActive
        ? 'EMBEDDING'
        : 'UNEMBEDDED';
    const deltas = [];
    if (p && Array.isArray(p.scopes)) {
      const shortMap = { episodes: 'EP', chapters: 'CH', facts: 'FACT', raw_index: 'RAW' };
      p.scopes.forEach((sc) => {
        const rem = Math.max(0, Number(sc.total || 0) - Number(sc.embedded || 0));
        if (rem > 0) deltas.push(`${shortMap[sc.scope] || sc.label} ${fmtNum(rem)}`);
      });
    }
    return {
      active: true,
      live,
      indeterminate,
      label,
      model: shortEmbedderModel(p && p.model),
      embedded,
      total,
      missing,
      percent,
      deltas,
    };
  }

  function renderIndexProgress() {
    const wrap = $('search-wrap');
    const pill = $('search-idx-pill');
    const pillPct = $('search-idx-pct');
    const rail = $('search-idx-rail');
    const railFill = $('search-idx-fill');
    const spotBar = $('spot-idx-bar');
    const spotLabel = $('spot-idx-label');
    const spotModel = $('spot-idx-model');
    const spotCounts = $('spot-idx-counts');
    const spotPct = $('spot-idx-pct');
    const spotFill = $('spot-idx-fill');
    const spotBtn = $('btn-spot-embed-now');
    if (!wrap || !pill || !rail || !spotBar) return;

    const info = effectiveIndexProgress();
    if (!info) {
      wrap.classList.remove('indexing', 'idx-live', 'idx-indeterminate');
      pill.classList.add('hidden');
      rail.classList.add('hidden');
      spotBar.classList.add('hidden');
      spotBar.classList.remove('idx-live', 'idx-idle', 'idx-indeterminate');
      if (spotBtn) spotBtn.classList.add('hidden');
      return;
    }

    const pctText = info.indeterminate ? 'LIVE' : fmtIndexPercent(info.percent, info.missing);
    const widthCss = info.indeterminate ? '34%' : `${Math.max(2, Math.min(100, info.percent)).toFixed(2)}%`;

    // Topbar search progress meter shows ONLY while embedding/indexing is actively taking place
    // (never leaves a stuck 99.9% bar when idle items are just waiting for `embed-missing`).
    if (info.live) {
      wrap.classList.add('indexing', 'idx-live');
      wrap.classList.toggle('idx-indeterminate', info.indeterminate);
      pill.classList.remove('hidden');
      rail.classList.remove('hidden');
      pillPct.textContent = pctText;
      railFill.style.width = widthCss;

      const tipBits = [
        info.label,
        info.total > 0 ? `${fmtNum(info.embedded)} / ${fmtNum(info.total)} embedded` : null,
        info.missing > 0 ? `${fmtNum(info.missing)} remaining` : null,
        info.model || null,
      ].filter(Boolean);
      pill.title = tipBits.join(' · ');
    } else {
      wrap.classList.remove('indexing', 'idx-live', 'idx-indeterminate');
      pill.classList.add('hidden');
      rail.classList.add('hidden');
    }

    spotBar.classList.remove('hidden');
    spotBar.classList.toggle('idx-live', info.live);
    spotBar.classList.toggle('idx-idle', !info.live);
    spotBar.classList.toggle('idx-indeterminate', info.indeterminate);
    spotLabel.textContent = info.label;
    spotModel.textContent = info.model || '';
    const countBits = [];
    if (info.total > 0) countBits.push(`${fmtNum(info.embedded)} / ${fmtNum(info.total)}`);
    if (info.missing > 0) countBits.push(`${fmtNum(info.missing)} left`);
    if (info.deltas.length && info.deltas.length <= 3) countBits.push(info.deltas.join(' · '));
    spotCounts.textContent = countBits.join(' · ');
    spotPct.textContent = pctText;
    spotFill.style.width = widthCss;
    if (spotBtn) {
      spotBtn.classList.toggle('hidden', info.live || info.missing <= 0);
      spotBtn.disabled = Boolean(state.localIndexing);
    }
    if (reembedOpen()) renderReembedModal();
  }

  function detectReembedChanges(prev, next) {
    if (!prev || !next) return null;
    const nextBackend = (next.embedder_backend || 'onnx').toLowerCase();
    if (nextBackend === 'none') return null;
    const items = [];
    const fmt = (v, unit = '') => (v === null || v === undefined || v === '' ? 'default' : `${v}${unit}`);
    if ((prev.embedder_backend || 'onnx').toLowerCase() !== nextBackend) {
      items.push(['Backend', fmt(prev.embedder_backend).toUpperCase(), nextBackend.toUpperCase()]);
    }
    if ((prev.embedder_model || '') !== (next.embedder_model || '')) {
      items.push(['Model', fmt(prev.embedder_model), fmt(next.embedder_model)]);
    }
    if (nextBackend === 'http' && (prev.embedder_http_url || null) !== (next.embedder_http_url || null)) {
      items.push(['Endpoint', fmt(prev.embedder_http_url), fmt(next.embedder_http_url)]);
    }
    if ((prev.embedder_dims ?? null) !== (next.embedder_dims ?? null)) {
      items.push(['Dimensions', fmt(prev.embedder_dims, 'D'), fmt(next.embedder_dims, 'D')]);
    }
    if ((prev.embedder_chunk_chars ?? null) !== (next.embedder_chunk_chars ?? null)) {
      items.push(['Chunk Window', fmt(prev.embedder_chunk_chars, ' ch'), fmt(next.embedder_chunk_chars, ' ch')]);
    }
    if ((prev.embedder_chunk_overlap_chars ?? null) !== (next.embedder_chunk_overlap_chars ?? null)) {
      items.push(['Chunk Overlap', fmt(prev.embedder_chunk_overlap_chars, ' ch'), fmt(next.embedder_chunk_overlap_chars, ' ch')]);
    }
    if ((prev.embedder_doc_prefix || null) !== (next.embedder_doc_prefix || null)) {
      items.push(['Doc Prefix', fmt(prev.embedder_doc_prefix), fmt(next.embedder_doc_prefix)]);
    }
    if (nextBackend === 'onnx' && (prev.embedder_model_sha256 || null) !== (next.embedder_model_sha256 || null)) {
      const shortHex = (v) => (v ? `${String(v).slice(0, 12)}…` : 'catalog pin');
      items.push(['Model SHA-256', shortHex(prev.embedder_model_sha256), shortHex(next.embedder_model_sha256)]);
    }
    return items.length ? { items, rechunk: true } : null;
  }

  function fmtDurShort(secs) {
    const s = Math.max(0, Math.round(secs));
    if (s < 60) return `${s}s`;
    const m = Math.floor(s / 60);
    const r = s % 60;
    if (m < 60) return `${m}m ${String(r).padStart(2, '0')}s`;
    const h = Math.floor(m / 60);
    return `${h}h ${m % 60}m`;
  }

  const reembedOpen = () => !$('reembed-backdrop').classList.contains('hidden');

  function openReembedModal(changes, rechunk) {
    closeActiveDropdown();
    closeCmdk();
    closeSpotlight();
    $('tray-popover').classList.add('hidden');
    state.reembedModal = {
      changes: changes || [],
      rechunk: Boolean(rechunk),
      phase: state.localIndexing ? 'running' : 'confirm',
      startedAt: Date.now(),
      baselineEmbedded: null,
      result: null,
      error: null,
    };
    $('reembed-backdrop').classList.remove('hidden');
    if ($('reembed-modal-body')) delete $('reembed-modal-body').dataset.rmPhase;
    renderReembedModal();
  }

  function closeReembedModal() {
    $('reembed-backdrop').classList.add('hidden');
  }

  function renderReembedModal() {
    const rm = state.reembedModal;
    const body = $('reembed-modal-body');
    const footActs = $('reembed-foot-actions');
    const title = $('reembed-modal-title');
    if (!rm || !body || !footActs) return;

    // Fast in-place patch while running so 1.5s index ticks never reset .reembed-fill shimmer or drop button focus!
    if (rm.phase === 'running' && body.dataset.rmPhase === 'running') {
      const p = state.indexProgress;
      const total = p ? Number(p.total_items || 0) : 0;
      const embedded = p ? Number(p.embedded_items || 0) : 0;
      const missing = p ? Number(p.missing_items || 0) : 0;
      const pct = total > 0 ? Math.max(0, Math.min(100, Number(p.percent || 0))) : 0;
      if (rm.baselineEmbedded === null && total > 0) {
        rm.baselineEmbedded = rm.rechunk ? 0 : embedded;
      }
      const elapsedSec = Math.max(0.1, (Date.now() - (rm.startedAt || Date.now())) / 1000);
      const doneDelta = rm.baselineEmbedded !== null ? Math.max(0, embedded - rm.baselineEmbedded) : 0;
      const rate = doneDelta >= 5 && elapsedSec >= 0.5 ? doneDelta / elapsedSec : 0;
      const etaSec = rate > 0 && missing > 0 ? missing / rate : null;
      const statsBits = [fmtDurShort(elapsedSec)];
      if (rate > 0) statsBits.push(`${rate >= 10 ? Math.round(rate) : rate.toFixed(1)}/s`);
      if (etaSec !== null) statsBits.push(`ETA ${fmtDurShort(etaSec)}`);

      const lblEl = body.querySelector('.reembed-meter-top .mono-bright');
      const statEl = body.querySelector('.reembed-meter-top .mono-dim');
      const fillEl = body.querySelector('.reembed-fill');
      const nextLbl = total > 0 ? `${fmtNum(embedded)} / ${fmtNum(total)} · ${fmtIndexPercent(pct, missing)}` : 'INITIALIZING EMBEDDER…';
      const nextStat = statsBits.join(' · ');
      if (lblEl && lblEl.textContent !== nextLbl) lblEl.textContent = nextLbl;
      if (statEl && statEl.textContent !== nextStat) statEl.textContent = nextStat;
      if (fillEl) fillEl.style.width = total > 0 ? `${Math.max(2, pct).toFixed(2)}%` : '18%';

      const scopesEl = body.querySelector('.reembed-scopes');
      if (p && Array.isArray(p.scopes) && p.scopes.length) {
        const sSig = p.scopes.map((sc) => `${sc.label}:${sc.embedded}/${sc.total}`).join('|');
        if (scopesEl && scopesEl.dataset.sig !== sSig) {
          scopesEl.dataset.sig = sSig;
          clear(scopesEl);
          p.scopes.forEach((sc) => {
            const rem = Math.max(0, Number(sc.total || 0) - Number(sc.embedded || 0));
            scopesEl.appendChild(el('span', `diag-pill ${rem === 0 ? 'ok' : ''}`, `${sc.label}: ${fmtNum(sc.embedded)} / ${fmtNum(sc.total)}`));
          });
        }
      }
      return;
    }

    body.dataset.rmPhase = rm.phase;
    clear(body);
    clear(footActs);

    title.textContent = rm.phase === 'running'
      ? 'RE-EMBEDDING MEMORIES'
      : rm.phase === 'done'
        ? 'RE-EMBED COMPLETE'
        : rm.phase === 'error'
          ? 'RE-EMBED FAILED'
          : 'RE-EMBED MEMORIES';

    if (rm.changes.length) {
      const box = el('div', 'reembed-changes');
      rm.changes.forEach(([k, a, b]) => {
        const row = el('div', 'reembed-change-row');
        const val = el('div', 'reembed-change-val');
        val.append(
          el('span', 'reembed-old', a),
          el('span', 'reembed-arrow', '→'),
          el('span', 'reembed-new', b)
        );
        row.append(el('span', 'reembed-change-key', k), val);
        box.appendChild(row);
      });
      body.appendChild(box);
    }

    if (rm.phase === 'confirm') {
      body.appendChild(el(
        'div',
        'cfg-desc',
        'Existing vectors were built under your previous embedder settings. Re-embedding rebuilds vectors across episodes, chapters, facts, and raw transcripts in the background.'
      ));
      const btnLater = el('button', 'mini-btn', 'LATER');
      btnLater.type = 'button';
      btnLater.addEventListener('click', closeReembedModal);
      const btnGo = el('button', 'inv-btn', 'RE-EMBED NOW');
      btnGo.type = 'button';
      btnGo.addEventListener('click', () => runReembedFromModal());
      footActs.append(btnLater, btnGo);
      return;
    }

    if (rm.phase === 'running') {
      const p = state.indexProgress;
      const total = p ? Number(p.total_items || 0) : 0;
      const embedded = p ? Number(p.embedded_items || 0) : 0;
      const missing = p ? Number(p.missing_items || 0) : 0;
      const pct = total > 0 ? Math.max(0, Math.min(100, Number(p.percent || 0))) : 0;
      if (rm.baselineEmbedded === null && total > 0) {
        rm.baselineEmbedded = rm.rechunk ? 0 : embedded;
      }
      const elapsedSec = Math.max(0.1, (Date.now() - (rm.startedAt || Date.now())) / 1000);
      const doneDelta = rm.baselineEmbedded !== null ? Math.max(0, embedded - rm.baselineEmbedded) : 0;
      const rate = doneDelta >= 5 && elapsedSec >= 0.5 ? doneDelta / elapsedSec : 0;
      const etaSec = rate > 0 && missing > 0 ? missing / rate : null;

      const statsBits = [fmtDurShort(elapsedSec)];
      if (rate > 0) statsBits.push(`${rate >= 10 ? Math.round(rate) : rate.toFixed(1)}/s`);
      if (etaSec !== null) statsBits.push(`ETA ${fmtDurShort(etaSec)}`);

      const meter = el('div', 'reembed-meter');
      const top = el('div', 'reembed-meter-top');
      top.append(
        el('span', 'mono-bright', total > 0 ? `${fmtNum(embedded)} / ${fmtNum(total)} · ${fmtIndexPercent(pct, missing)}` : 'INITIALIZING EMBEDDER…'),
        el('span', 'mono-dim', statsBits.join(' · '))
      );
      const track = el('div', 'reembed-track');
      const fill = el('div', 'reembed-fill');
      fill.style.width = total > 0 ? `${Math.max(2, pct).toFixed(2)}%` : '18%';
      track.appendChild(fill);
      meter.append(top, track);

      if (p && Array.isArray(p.scopes) && p.scopes.length) {
        const scopes = el('div', 'reembed-scopes');
        p.scopes.forEach((sc) => {
          const rem = Math.max(0, Number(sc.total || 0) - Number(sc.embedded || 0));
          scopes.appendChild(el(
            'span',
            `diag-pill ${rem === 0 ? 'ok' : ''}`,
            `${sc.label}: ${fmtNum(sc.embedded)} / ${fmtNum(sc.total)}`
          ));
        });
        meter.appendChild(scopes);
      }
      body.appendChild(meter);
      const btnBg = el('button', 'mini-btn accent', 'RUN IN BACKGROUND');
      btnBg.type = 'button';
      btnBg.addEventListener('click', closeReembedModal);
      footActs.appendChild(btnBg);
      return;
    }

    if (rm.phase === 'done') {
      const doneText = (rm.result && rm.result.summary)
        ? String(rm.result.summary).replace(/\s*✓\s*$/u, '')
        : 'Memories re-embedded.';
      body.appendChild(el('div', 'mono-bright', doneText));
      const btnDone = el('button', 'inv-btn', 'DONE');
      btnDone.type = 'button';
      btnDone.addEventListener('click', closeReembedModal);
      footActs.appendChild(btnDone);
      return;
    }

    body.appendChild(el('div', 'fault-msg', rm.error || 'Re-embedding failed.'));
    const btnClose = el('button', 'mini-btn', 'CLOSE');
    btnClose.type = 'button';
    btnClose.addEventListener('click', closeReembedModal);
    const btnRetry = el('button', 'inv-btn', 'RETRY');
    btnRetry.type = 'button';
    btnRetry.addEventListener('click', () => runReembedFromModal());
    footActs.append(btnClose, btnRetry);
  }

  async function runReembedFromModal() {
    if (!state.reembedModal || state.localIndexing) return;
    const rm = state.reembedModal;
    rm.phase = 'running';
    rm.startedAt = Date.now();
    rm.baselineEmbedded = 0;
    rm.error = null;
    rm.result = null;
    if (rm.isPreview) {
      const prevProg = state.indexProgress;
      const total = 22852;
      let step = 0;
      const steps = [0.14, 0.39, 0.68, 0.91, 1.0];
      const tick = () => {
        if (!state.reembedModal || !state.reembedModal.isPreview) return;
        const frac = steps[Math.min(step, steps.length - 1)];
        const emb = Math.round(total * frac);
        state.indexProgress = {
          active: frac < 1,
          embed_lock_active: frac < 1,
          total_items: total,
          embedded_items: emb,
          missing_items: total - emb,
          percent: frac * 100,
          model: 'Snowflake/snowflake-arctic-embed-m-v2.0',
          scopes: [
            { scope: 'episodes', label: 'Episodes', embedded: Math.round(684 * frac), total: 684 },
            { scope: 'chapters', label: 'Chapters', embedded: Math.round(99 * frac), total: 99 },
            { scope: 'facts', label: 'Facts', embedded: Math.round(85 * frac), total: 85 },
            { scope: 'raw_index', label: 'Raw', embedded: Math.round(21984 * frac), total: 21984 },
          ],
        };
        if (frac >= 1) {
          rm.phase = 'done';
          rm.result = { ok: true, summary: 'Memories re-embedded: 22,852 / 22,852 indexed (256D)' };
          renderReembedModal();
          setTimeout(() => { state.indexProgress = prevProg; renderIndexProgress(); }, 300);
          return;
        }
        renderReembedModal();
        step += 1;
        setTimeout(tick, 650);
      };
      tick();
      return;
    }
    renderReembedModal();
    await triggerEmbedMissing({ rechunk: rm.rechunk, fromModal: true });
  }

  async function triggerEmbedMissing({ rechunk = false, fromModal = false } = {}) {
    if (state.localIndexing) return;
    setLocalIndexing(rechunk ? 'RE-EMBEDDING' : 'EMBEDDING', false);
    try {
      const res = await invoke('run_embed_missing', { rechunk });
      await refreshIndexProgress();
      if (state.reembedModal && (fromModal || reembedOpen())) {
        state.reembedModal.phase = res.ok ? 'done' : 'error';
        state.reembedModal.result = res;
        if (!res.ok) state.reembedModal.error = res.summary || 'Re-embedding failed';
        renderReembedModal();
      }
      showToast(res.summary, !res.ok);
    } catch (err) {
      if (state.reembedModal && (fromModal || reembedOpen())) {
        state.reembedModal.phase = 'error';
        state.reembedModal.error = errText(err);
        renderReembedModal();
      }
      reportFault('EMBED MISSING FAILED')(err);
    } finally {
      setLocalIndexing(null);
      await refreshIndexProgress();
    }
  }

  async function refreshIndexProgress() {
    if (indexPollInFlight) return;
    indexPollInFlight = true;
    try {
      const prog = await invoke('get_index_progress');
      state.indexProgress = prog;
      renderIndexProgress();
      syncIndexPoller();
    } catch (_) {
      /* ignore transient poll error */
    } finally {
      indexPollInFlight = false;
    }
  }

  let indexPollIntervalMs = 0;

  function syncIndexPoller() {
    const ftsOnly = isEmbedderFtsOnly();
    const fast = Boolean(
      state.localIndexing
      || (!ftsOnly && state.indexProgress && state.indexProgress.embed_lock_active)
    );
    const slow = Boolean(!fast && !ftsOnly && state.indexProgress && state.indexProgress.active);
    const targetMs = fast ? 1500 : slow ? 8000 : 0;
    if (targetMs === indexPollIntervalMs) return;
    if (indexPollTimer) {
      clearInterval(indexPollTimer);
      indexPollTimer = null;
    }
    indexPollIntervalMs = targetMs;
    if (targetMs > 0) {
      indexPollTimer = setInterval(() => {
        if (!bootSplash.active) refreshIndexProgress();
      }, targetMs);
    }
  }

  // ---- SPOTLIGHT: ONE SEARCH ACROSS EVERY TIER ----
  const SPOT_KINDS = [
    [null, 'ALL', null], ['episode', 'EPISODES', 'EPISODE'], ['dream', 'DREAMS', 'DREAM'],
    ['chapter', 'CHAPTERS', 'CHAPTER'], ['fact', 'FACTS', 'FACT'], ['core', 'CORE', 'CORE'],
    ['raw', 'RAW', 'RAW'],
  ];
  // Disjoint base tiers for ALL total (`dream` is a subset of `episode`, never double-counted).
  const SPOT_BASE_KINDS = ['episode', 'chapter', 'fact', 'core', 'raw'];
  const SPOT_LIMIT = 60;
  const spot = { kind: null, hits: [], counts: null, corruptRawSkipped: 0, rows: [], idx: 0, seq: 0, timer: null, ranQuery: '', returnFocus: null };
  const spotOpen = () => !$('spotlight-backdrop').classList.contains('hidden');
  const spotQuery = () => $('spotlight-input').value.trim();

  function openSpotlight(text) {
    const inp = $('spotlight-input');
    if (!spotOpen()) {
      closeActiveDropdown();
      closeCmdk();
      $('tray-popover').classList.add('hidden');
      const from = document.activeElement;
      spot.returnFocus = from && from !== $('search-input') ? from : null;
      $('spotlight-backdrop').classList.remove('hidden');
    }
    if (text !== undefined) inp.value = text;
    inp.focus();
    if (text === undefined) inp.select();
    renderIndexProgress();
    if (!isEmbedderFtsOnly() || !state.indexProgress) refreshIndexProgress();
    onSpotInput();
  }

  function closeSpotlight(restoreFocus = true) {
    if (!spotOpen()) return;
    clearTimeout(spot.timer);
    spot.seq++; // whatever is in flight no longer has anywhere to land
    $('spotlight-backdrop').classList.add('hidden');
    $('spotlight-input').blur();
    if (restoreFocus && spot.returnFocus && spot.returnFocus.isConnected && spot.returnFocus !== document.body) spot.returnFocus.focus();
  }

  function onSpotInput() {
    $('search-input').value = $('spotlight-input').value;
    $('btn-spotlight-clear').classList.toggle('hidden', !$('spotlight-input').value);
    clearTimeout(spot.timer);
    spot.seq++; // typing invalidates the running search right away, not after the debounce
    if (!spotQuery()) {
      Object.assign(spot, { hits: [], counts: null, corruptRawSkipped: 0, ranQuery: '' });
      renderSpotKinds();
      renderSpotHits();
      return;
    }
    spot.timer = setTimeout(runSpotSearch, 90);
  }

  async function runSpotSearch() {
    clearTimeout(spot.timer);
    const seq = ++spot.seq;
    const query = spotQuery();
    if (!query) return;
    try {
      const res = await invoke('spotlight_search', { query, kind: spot.kind, limit: SPOT_LIMIT });
      if (seq !== spot.seq) return;
      Object.assign(spot, {
        hits: res.hits || [],
        counts: res.counts || {},
        corruptRawSkipped: Number(res.corrupt_raw_skipped || 0),
        ranQuery: query,
      });
      renderSpotKinds();
      renderSpotHits();
    } catch (err) {
      if (seq !== spot.seq) return;
      Object.assign(spot, { hits: [], counts: null, corruptRawSkipped: 0, ranQuery: query });
      renderSpotKinds();
      renderSpotHits(`Search failed: ${errText(err)}`);
    }
  }

  const spotCount = (kind) => (kind
    ? Number(spot.counts[kind] || 0)
    : SPOT_BASE_KINDS.reduce((n, k) => n + Number(spot.counts[k] || 0), 0));

  function renderSpotKinds() {
    const host = $('spotlight-kinds');
    clear(host);
    SPOT_KINDS.forEach(([kind, label]) => {
      const on = spot.kind === kind;
      const btn = el('button', 'spot-kind' + (on ? ' active' : ''), label);
      btn.type = 'button';
      btn.tabIndex = -1;
      btn.setAttribute('aria-pressed', String(on));
      if (spot.counts) {
        btn.appendChild(el('span', 'spot-kind-n', `(${fmtNum(spotCount(kind))})`));
        if (!spotCount(kind)) btn.classList.add('zero');
      }
      btn.addEventListener('mousedown', (e) => e.preventDefault()); // the caret stays in the search field
      btn.addEventListener('click', () => setSpotKind(kind));
      host.appendChild(btn);
    });
  }

  function setSpotKind(kind) {
    spot.kind = kind;
    renderSpotKinds();
    runSpotSearch();
  }

  // The store matches every whitespace-separated word literally, so mark exactly those.
  function spotTerms(query) {
    const words = query.split(/\s+/).map((w) => w.replace(/^["“”]+|["“”]+$/g, '') || w).filter(Boolean);
    return [...new Set(words.map((w) => w.toLowerCase()))].sort((a, b) => b.length - a.length);
  }
  const termRegex = (terms) => (terms.length
    ? new RegExp(`(${terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|')})`, 'giu')
    : null);

  function appendHighlighted(host, text, re) {
    if (!re) { host.appendChild(document.createTextNode(text)); return host; }
    text.split(re).forEach((part, i) => { // split with one capture group alternates plain, match, plain…
      if (part) host.appendChild(i % 2 ? el('mark', 'hl', part) : document.createTextNode(part));
    });
    return host;
  }

  function renderSpotHits(fault) {
    const host = $('spotlight-list');
    clear(host);
    spot.rows = [];
    $('spotlight-input').removeAttribute('aria-activedescendant');
    const total = spot.counts ? spotCount(spot.kind) : 0;
    const totalParts = [];
    if (spot.hits.length && total > spot.hits.length) {
      totalParts.push(`TOP ${spot.hits.length} OF ${fmtNum(total)}`);
    }
    if (spot.corruptRawSkipped > 0) {
      totalParts.push(`${fmtNum(spot.corruptRawSkipped)} CORRUPT RAW SKIPPED`);
    }
    const spotTotalEl = $('spotlight-total');
    spotTotalEl.textContent = totalParts.join(' · ');
    spotTotalEl.title = spot.corruptRawSkipped > 0
      ? `${fmtNum(spot.corruptRawSkipped)} corrupt raw_index row(s) skipped during Zstd decode`
      : '';
    if (fault || !spot.hits.length) {
      const idle = 'Searches episodes, dreams, chapters, facts, core memory and raw turns.';
      const box = el('div', 'spot-empty' + (fault ? ' fault' : ''), fault || (spot.ranQuery ? `Nothing matches “${spot.ranQuery}”.` : idle));
      host.appendChild(box);
      return;
    }
    const re = termRegex(spotTerms(spot.ranQuery));
    spot.rows = spot.hits.map((hit, i) => {
      const row = el('div', 'spot-hit');
      row.id = `spot-hit-${i}`;
      row.setAttribute('role', 'option');
      const pill = el('span', `spot-pill kind-${hit.kind}`, (SPOT_KINDS.find(([k]) => k === hit.kind) || [])[2] || String(hit.kind).toUpperCase());
      const main = el('div', 'spot-main');
      main.appendChild(appendHighlighted(el('div', 'spot-title'), hit.title || hit.id, re));
      if (hit.excerpt) main.appendChild(appendHighlighted(el('div', 'spot-excerpt'), hit.excerpt, re));
      const foot = el('div', 'ep-meta');
      const who = el('span', 'spot-agent', displayNameFor(hit.author_agent));
      who.style.color = colorFor(hit.author_agent);
      foot.append(who, ...dreamBadges(hit, { compact: true }), ...privacyBadges(hit, { compact: true }));
      if (hit.occurred_at || hit.date) foot.appendChild(stampEl(hit.occurred_at || hit.date, 'full', ''));
      const extra = hit.kind === 'raw' ? cleanWorkspace(hit.meta) : hit.meta;
      if (extra && extra !== hit.author_agent) foot.appendChild(el('span', 'spot-extra', extra));
      main.appendChild(foot);
      row.append(pill, makeAgentAvatar(hit.author_agent, { size: 26 }), main);
      row.addEventListener('mousemove', () => { if (spot.idx !== i) highlightSpot(i); });
      row.addEventListener('mousedown', (e) => e.preventDefault());
      row.addEventListener('click', () => openSpotHit(hit));
      host.appendChild(row);
      return row;
    });
    host.scrollTop = 0;
    highlightSpot(0);
  }

  function highlightSpot(idx, scroll) {
    spot.idx = idx;
    spot.rows.forEach((row, i) => { row.classList.toggle('active', i === idx); row.setAttribute('aria-selected', String(i === idx)); });
    if (!spot.rows[idx]) return;
    $('spotlight-input').setAttribute('aria-activedescendant', spot.rows[idx].id);
    if (scroll) spot.rows[idx].scrollIntoView({ block: 'nearest' });
  }

  // ---- OPENING A SEARCH HIT IN ITS HOME VIEW ----
  let openSeq = 0;
  async function openSpotHit(hit) {
    const seq = ++openSeq;
    const live = () => seq === openSeq; // opening another hit supersedes this one
    closeSpotlight(false);
    try {
      if (hit.kind === 'fact') await openFactHit(hit, live);
      else if (hit.kind === 'core') await openCoreHit(hit, live);
      else await openReaderHit(hit, live);
    } catch (err) {
      if (live()) reportFault('COULD NOT OPEN HIT')(err);
    }
  }

  async function openReaderHit(hit, live) {
    const fromDreamTab = spot.kind === 'dream';
    const load = { episode: findEpisode, chapter: findChapter, raw: findRawTurn }[hit.kind];
    if (!load) throw new Error(`unknown result kind ${hit.kind}`);
    const item = await load(hit);
    if (!live()) return;
    switchView('chronicle');
    if (state.selectedAuthor && state.selectedAuthor !== item.author_agent) setAuthorFilter(null);
    if (state.selectedEpistemicStatus !== 'all') { state.selectedEpistemicStatus = 'all'; mountStatusFilterSelect(); }
    const mode = hit.kind === 'raw'
      ? 'raw'
      : hit.kind === 'chapter'
        ? 'chapters'
        : (fromDreamTab && item.dream_kind)
          ? 'dreams'
          : 'episodes';
    if (state.feedMode !== mode) setFeedMode(mode);
    state.pinnedItem = { mode, item };
    if (mode === 'raw') state.selectedRaw = item;
    else if (mode === 'chapters') state.selectedChapter = item;
    else if (mode === 'dreams') state.selectedDream = item;
    else state.selectedEpisode = item;
    await loadFeed();
    const row = [...$('episode-list').children].find((n) => n.dataset.id === item.id);
    if (row && live()) { row.scrollIntoView({ block: 'nearest' }); row.focus({ preventScroll: true }); }
  }

  // No command fetches one episode by id, but the id is part of what list_episodes searches.
  async function findEpisode(hit) {
    const known = state.episodes.find((e) => e.id === hit.id)
      || state.dreams.find((e) => e.id === hit.id);
    if (known) return known;
    const authorHint = hit.author_agent || null;
    for (const query of [hit.id, hit.title].filter((s) => Boolean(s && String(s).trim()))) {
      const rows = await invoke('list_episodes', { query, author: authorHint, category: null, epistemicStatus: null, limit: 250 });
      const found = rows.find((e) => e.id === hit.id);
      if (found) return found;
    }
    if (authorHint && hit.id) {
      const rows = await invoke('list_episodes', { query: hit.id, author: null, category: null, epistemicStatus: null, limit: 250 });
      const found = rows.find((e) => e.id === hit.id);
      if (found) return found;
    }
    throw new Error(`episode ${hit.id} is not readable`);
  }

  async function findChapter(hit) {
    const ch = await invoke('get_chapter_detail', { id: hit.id });
    return { ...ch, tags: Array.isArray(ch.tags) ? ch.tags : [], isChapter: true };
  }

  // Threads repeat titles, but the excerpt is a literal slice of the turn, which singles it out.
  async function findRawTurn(hit) {
    const known = state.rawTurns.find((rt) => rt.id === hit.id);
    if (known) return known;
    const slice = (hit.excerpt || '').replace(/^…\S*\s/, '').replace(/\s\S*…$/, '');
    for (const query of [slice, hit.title].filter(Boolean)) {
      try {
        const rows = await invoke('list_raw_turns', { query, limit: 150 });
        const found = rows.find((rt) => rt.id === hit.id);
        if (found) return found;
      } catch (_) {
        // Fall through to synthetic turn hydration via get_raw_turn_content
      }
    }
    // Still not in reach: the hit plus its id (`conversation:step`) is enough for the reader
    const cut = hit.id.lastIndexOf(':');
    return {
      id: hit.id,
      conversation_id: cut > 0 ? hit.id.slice(0, cut) : hit.id,
      step_index: cut > 0 ? hit.id.slice(cut + 1) : '—',
      role: '',
      local_date: hit.date || '',
      occurred_at: hit.occurred_at || '',
      thread_title: hit.title,
      workspace: hit.meta,
      author_agent: hit.author_agent || '',
      model_name: hit.model_name || '',
      thread_kind: hit.thread_kind || '',
      snippet: hit.excerpt || '',
      char_count: 0,
    };
  }

  async function openFactHit(hit, live) {
    switchView('memory', { load: false });
    state.pinnedFact = null;
    state.factScopeFilter = 'all';
    state.factFilterQuery = '';
    syncFactLedgerToolbar();
    await loadMemoryAndFacts();
    if (!live()) return;
    if (!state.includeRetiredFacts && !state.facts.some((f) => f.id === hit.id)) {
      state.includeRetiredFacts = true;
      mountRetiredToggle();
      await loadFacts();
      if (!live()) return;
    }
    const found = state.facts.find((f) => f.id === hit.id);
    if (found) {
      const key = String(found.subject || 'other').trim().toLowerCase() || 'other';
      state.factCollapsedOverrides.set(key, true);
      state.factExpandedId = found.id;
      if (Number(found.history_count || 1) > 1) ensureFactHistory(found);
      renderFacts();
    } else {
      state.pinnedFact = hit;
      renderFacts();
    }
    const row = [...$('fact-list').children].find((n) => n.dataset.id === hit.id);
    if (row) flashNode(row);
  }

  async function openCoreHit(hit, live) {
    switchView('memory', { load: false });
    await loadMemoryAndFacts();
    if (!live()) return;
    const section = state.coreSections.find((s) => `${s.scope}:${s.section}` === hit.id);
    if (!section) throw new Error(`core section ${hit.id} is no longer present`);
    state.scopeFilter = '';
    state.selectedScope = section.scope;
    renderCoreTabs();
    renderCoreSections();
    const tab = [...$('core-scope-tabs').children].find((n) => n.dataset.scope === section.scope);
    if (tab) tab.scrollIntoView({ block: 'nearest' });
    const card = [...$('core-sections').children].find((n) => n.dataset.section === section.section);
    if (card) flashNode(card);
  }

  function resolveEffectiveTheme(pref) {
    if (pref === 'dark' || pref === 'light') return pref;
    if (state.osAppTheme === 'light' || state.osAppTheme === 'dark') return state.osAppTheme;
    return (window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches) ? 'light' : 'dark';
  }

  function syncThemeButtonIcon() {
    const btn = $('btn-theme');
    const svg = $('icon-theme-svg');
    if (!btn || !svg) return;
    const pref = state.themePref;
    const modeLabel = pref === 'system'
      ? `System Sync (${state.theme === 'dark' ? 'Dark' : 'Light'})`
      : pref === 'light' ? 'Archival Paper Light' : 'Gunmetal Dark';
    btn.title = `Theme: ${modeLabel}`;
    btn.setAttribute('aria-label', `Theme: ${modeLabel}`);
    clear(svg);
    const ns = 'http://www.w3.org/2000/svg';
    const add = (tag, attrs) => {
      const node = document.createElementNS(ns, tag);
      Object.entries(attrs).forEach(([k, v]) => node.setAttribute(k, String(v)));
      svg.appendChild(node);
    };
    if (pref === 'system') {
      add('circle', { cx: 12, cy: 12, r: 9 });
      add('path', { d: 'M12 3a9 9 0 0 0 0 18z', fill: 'currentColor', stroke: 'none' });
    } else if (pref === 'light') {
      add('path', { d: 'M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z' });
    } else {
      add('circle', { cx: 12, cy: 12, r: 5 });
      [
        [12, 2, 12, 4], [12, 20, 12, 22], [4.22, 4.22, 5.64, 5.64], [18.36, 18.36, 19.78, 19.78],
        [2, 12, 4, 12], [20, 12, 22, 12], [4.22, 19.78, 5.64, 18.36], [18.36, 5.64, 19.78, 4.22],
      ].forEach(([x1, y1, x2, y2]) => add('line', { x1, y1, x2, y2 }));
    }
  }

  function redrawThemedSurfaces() {
    if (typeof drawHero3DTerrain === 'function') {
      try { drawHero3DTerrain(performance.now()); } catch (_) { /* canvas hidden */ }
    }
    if (setupOpen()) renderSetupWizard();
    if (avatarCropOpen()) renderAvatarCropEditor();
    if (!state.overview) return;
    mountWizardControls();
    mountStatusFilterSelect();
    renderLineageBars(state.overview.lineages, { forceAvatar: true });
    renderHatchBar(state.overview.lineages);
    renderSparkline((state.ops && state.ops.activity_30d) || [], { forceColor: true });
    lastHeroChainSig = '';
    lastHeroBadgeSig = '';
    syncHeroChainBadge();
    renderFeed();
    if (state.coreSections.length) {
      renderCoreTabs({ force: true });
      renderCoreSections({ force: true });
    }
    if (state.facts.length) renderFacts({ force: true });
    if (state.hubs.length) renderHubList({ force: true });
    if (state.graph) {
      syncEvidenceUi();
      if (state.graphDetailNode) showGraphNodeDetail(state.graphDetailNode);
      if (state.graph3dMode || state.graphAllMode) {
        if (typeof draw3DConstellation === 'function') {
          try { draw3DConstellation(0); } catch (_) { /* ignore */ }
        }
      } else {
        renderCausalGraph2D();
      }
    }
    renderOps({ force: true });
    if (state.view === 'dreaming') renderDreaming();
    if (state.view === 'settings') renderSettingsPanel();
    if (spotOpen()) renderSpotHits();
  }

  function applyTheme(theme) {
    const resolved = theme === 'light' ? 'light' : 'dark';
    const changed = state.theme !== resolved;
    state.theme = resolved;
    document.documentElement.setAttribute('data-theme', resolved);
    syncThemeButtonIcon();
    return changed;
  }

  function setThemePreference(pref, { persist = true } = {}) {
    const norm = (pref === 'dark' || pref === 'light' || pref === 'system') ? pref : 'system';
    state.themePref = norm;
    try { localStorage.setItem('kiroku.theme', norm); } catch (_) { /* storage disabled */ }
    const changed = applyTheme(resolveEffectiveTheme(norm));
    if (persist) {
      try {
        invoke('set_appearance_prefs', {
          uiTheme: norm,
          trayStyle: state.trayStyle,
          trayMode: state.trayMode,
        }).then((snap) => {
          if (snap) {
            state.osAppTheme = snap.os_app_theme || state.osAppTheme;
            state.osTrayTheme = snap.os_tray_theme || state.osTrayTheme;
            if (state.themePref === 'system' && applyTheme(resolveEffectiveTheme('system'))) {
              redrawThemedSurfaces();
            }
          }
        }).catch(() => {
          try { invoke('set_window_theme', { theme: norm }).catch(() => {}); } catch (_) { /* ignore */ }
        });
      } catch (_) { /* browser / headless */ }
    }
    if (changed) redrawThemedSurfaces();
    else if (state.view === 'settings' && state.settingsSection === 'general') renderSettingsPanel();
  }

  function setTrayAppearance(style, mode) {
    state.trayStyle = style === 'colored' ? 'colored' : 'monochrome';
    state.trayMode = (mode === 'dark' || mode === 'light' || mode === 'system') ? mode : 'system';
    try {
      invoke('set_appearance_prefs', {
        uiTheme: state.themePref,
        trayStyle: state.trayStyle,
        trayMode: state.trayMode,
      }).then((snap) => {
        if (snap) {
          state.osAppTheme = snap.os_app_theme || state.osAppTheme;
          state.osTrayTheme = snap.os_tray_theme || state.osTrayTheme;
        }
        if (state.view === 'settings' && state.settingsSection === 'general') renderSettingsPanel();
      }).catch(() => {});
    } catch (_) { /* browser / headless */ }
    if (state.view === 'settings' && state.settingsSection === 'general') renderSettingsPanel();
  }

  async function toggleAutostart(target, enabled) {
    state.autostartBusy[target] = true;
    if (state.view === 'settings' && state.settingsSection === 'general') renderSettingsPanel();
    try {
      const next = await invoke('set_autostart_enabled', { target, enabled });
      state.autostart = next;
      const label = target === 'app' ? 'Kiroku Chronicle' : 'Kiroku Daemon';
      showToast(`${label} login auto-launch ${enabled ? 'enabled' : 'disabled'}`);
    } catch (err) {
      reportFault('AUTO-LAUNCH UPDATE FAILED')(err);
    } finally {
      state.autostartBusy[target] = false;
      if (state.view === 'settings' && state.settingsSection === 'general') renderSettingsPanel();
    }
  }

  function computeSystemBadge() {
    if (state.previewBadge === 'alert') {
      return { kind: 'alert', tooltip: 'Kiroku Chronicle — System Alert (Preview)' };
    }
    if (state.previewBadge === 'update') {
      return { kind: 'update', tooltip: 'Kiroku Chronicle — Update Available (Preview)' };
    }
    if (state.configOriginal && state.configOriginal.config_error) {
      return { kind: 'alert', tooltip: 'Kiroku Chronicle — config.toml parse error' };
    }
    if (state.verifyResult && state.verifyResult.ok === false) {
      return { kind: 'alert', tooltip: 'Kiroku Chronicle — Integrity verification alert' };
    }
    if (state.ops && !state.ops.daemon_socket_present) {
      return { kind: 'alert', tooltip: 'Kiroku Chronicle — Daemon offline' };
    }
    if (state.updateInfo && state.updateInfo.update_available && state.updateInfo.latest_version) {
      return { kind: 'update', tooltip: `Kiroku Chronicle — Update v${state.updateInfo.latest_version} available` };
    }
    if (state.postUpdateState && state.postUpdateState.needs_reconcile) {
      return { kind: 'update', tooltip: 'Kiroku Chronicle — Post-update verification pending' };
    }
    return { kind: 'none', tooltip: 'Kiroku Chronicle' };
  }

  function syncSystemBadge(force = false) {
    const next = computeSystemBadge();
    const key = `${next.kind}|${next.tooltip}`;
    if (!force && key === state.lastBadgeKey) return;
    state.lastBadgeKey = key;
    try {
      invoke('set_status_badge', { kind: next.kind, tooltip: next.tooltip }).catch(() => {});
    } catch (_) { /* browser / headless */ }
  }

  // Lineage colours are baked into nodes, so every loaded surface is redrawn from state,
  // including hidden ones; otherwise they keep the old palette when reopened.
  function toggleTheme() {
    closeActiveDropdown();
    const next = state.themePref === 'system' ? 'dark' : state.themePref === 'dark' ? 'light' : 'system';
    setThemePreference(next);
  }

  function setFeedMode(mode) {
    state.feedMode = mode;
    state.pinnedItem = null;
    [['subtab-episodes', 'episodes'], ['subtab-dreams', 'dreams'], ['subtab-chapters', 'chapters'], ['subtab-raw', 'raw']].forEach(([id, m]) => {
      $(id).classList.toggle('active', mode === m);
      $(id).setAttribute('aria-pressed', String(mode === m));
    });
    $('episode-list').scrollTop = 0;
    return loadFeed();
  }

  // ---- GLOBAL FAST HUD TOOLTIPS (replaces slow native OS title boxes) ----
  (() => {
    const tipEl = el('div', 'kc-tooltip');
    tipEl.setAttribute('role', 'tooltip');
    document.body.appendChild(tipEl);

    let activeTarget = null;
    let showTimer = null;
    let lastHideAt = 0;

    function resolveTipTarget(node) {
      let cur = node;
      while (cur && cur !== document.body && cur !== document.documentElement) {
        if (cur.nodeType === 1) {
          const nativeTitle = cur.getAttribute('title');
          if (nativeTitle && nativeTitle.trim()) {
            cur.setAttribute('data-tip', nativeTitle.trim());
            cur.removeAttribute('title');
            return cur;
          }
          if (cur.getAttribute('data-tip')) return cur;
        }
        cur = cur.parentNode;
      }
      return null;
    }

    function positionTip(target) {
      if (!target || !target.isConnected) { hideTip(); return; }
      const rect = target.getBoundingClientRect();
      if (rect.width === 0 && rect.height === 0) { hideTip(); return; }
      const margin = 10;
      const gap = 7;
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      const tw = tipEl.offsetWidth;
      const th = tipEl.offsetHeight;

      // Prefer centered above control; flip below if near top edge
      let top = rect.top - th - gap;
      if (top < margin) {
        const below = rect.bottom + gap;
        top = below + th <= vh - margin ? below : Math.max(margin, vh - th - margin);
      }
      let left = rect.left + (rect.width - tw) / 2;
      if (left < margin) left = margin;
      if (left + tw > vw - margin) left = Math.max(margin, vw - tw - margin);

      tipEl.style.left = `${Math.round(left)}px`;
      tipEl.style.top = `${Math.round(top)}px`;
    }

    function showTip(target) {
      if (!target || !target.isConnected) return;
      const nativeTitle = target.getAttribute('title');
      if (nativeTitle && nativeTitle.trim()) {
        target.setAttribute('data-tip', nativeTitle.trim());
        target.removeAttribute('title');
      }
      const text = (target.getAttribute('data-tip') || '').trim();
      if (!text) return;
      tipEl.textContent = text;
      const isWarn = target.classList.contains('warn')
        || target.classList.contains('needs-waiver')
        || target.classList.contains('dream-waiver-pill');
      const isLocked = target.classList.contains('locked')
        || target.classList.contains('is-locked')
        || Boolean(target.disabled);
      tipEl.classList.toggle('warn', isWarn);
      tipEl.classList.toggle('locked', !isWarn && isLocked);
      tipEl.classList.add('show');
      positionTip(target);
    }

    function hideTip() {
      if (showTimer) { clearTimeout(showTimer); showTimer = null; }
      if (tipEl.classList.contains('show')) {
        tipEl.classList.remove('show');
        lastHideAt = Date.now();
      }
      activeTarget = null;
    }

    function scheduleTip(target) {
      if (activeTarget === target && tipEl.classList.contains('show')) return;
      if (showTimer) { clearTimeout(showTimer); showTimer = null; }
      activeTarget = target;
      // Snappy 170ms cold hover; near-instant 45ms warm handoff between sibling controls
      const delay = (tipEl.classList.contains('show') || (Date.now() - lastHideAt) < 320) ? 45 : 170;
      showTimer = setTimeout(() => {
        showTimer = null;
        if (activeTarget === target) showTip(target);
      }, delay);
    }

    document.addEventListener('pointerover', (e) => {
      const target = resolveTipTarget(e.target);
      if (!target) {
        if (activeTarget) hideTip();
        return;
      }
      if (target !== activeTarget) scheduleTip(target);
    }, true);

    document.addEventListener('pointerout', (e) => {
      if (!activeTarget) return;
      const rel = e.relatedTarget;
      if (rel && activeTarget.contains(rel)) return;
      const next = rel ? resolveTipTarget(rel) : null;
      if (next && next !== activeTarget) scheduleTip(next);
      else hideTip();
    }, true);

    document.addEventListener('focusin', (e) => {
      const target = resolveTipTarget(e.target);
      if (target && target.matches(':focus-visible')) scheduleTip(target);
    }, true);
    document.addEventListener('focusout', hideTip, true);
    document.addEventListener('pointerdown', hideTip, true);
    document.addEventListener('scroll', hideTip, true);
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape') hideTip(); }, true);
    window.addEventListener('blur', hideTip);
  })();

  // ---- WIRE EVENTS ----
  // The top bar field is a doorway: typing or clicking continues in Spotlight with the same text.
  $('search-input').addEventListener('input', (e) => { if (!e.isComposing) openSpotlight(e.target.value); });
  $('search-input').addEventListener('compositionend', (e) => openSpotlight(e.target.value));
  $('search-input').addEventListener('click', () => openSpotlight());
  $('search-input').addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    if (e.key === 'Enter' || e.key === 'ArrowDown') { e.preventDefault(); openSpotlight(); }
  });
  $('spotlight-input').addEventListener('input', onSpotInput);
  $('spotlight-input').addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (spot.rows.length) highlightSpot((spot.idx + (e.key === 'ArrowDown' ? 1 : -1) + spot.rows.length) % spot.rows.length, true);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      // Results on screen may belong to an earlier query while a newer one is pending
      if (spot.ranQuery !== spotQuery()) runSpotSearch();
      else if (spot.hits[spot.idx]) openSpotHit(spot.hits[spot.idx]);
    } else if (e.key === 'Tab') { // the dialog is modal, so Tab walks its scopes
      e.preventDefault();
      const at = SPOT_KINDS.findIndex(([k]) => k === spot.kind);
      setSpotKind(SPOT_KINDS[(at + (e.shiftKey ? -1 : 1) + SPOT_KINDS.length) % SPOT_KINDS.length][0]);
    }
  });
  $('btn-spotlight-clear').addEventListener('click', () => { $('spotlight-input').value = ''; onSpotInput(); $('spotlight-input').focus(); });
  $('spotlight-backdrop').addEventListener('click', (e) => { if (e.target === $('spotlight-backdrop')) closeSpotlight(); });

  $('scope-filter-input').addEventListener('input', (e) => { state.scopeFilter = e.target.value; renderCoreTabs(); });
  $('scope-filter-input').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      const first = $('core-scope-tabs').querySelector('.scope-tab');
      if (first) { e.preventDefault(); selectScope(first.dataset.scope); }
    } else if (e.key === 'Escape' && state.scopeFilter) {
      e.stopPropagation();
      state.scopeFilter = '';
      renderCoreTabs();
    }
  });
  let cfgPathCopyTimer = null;
  $('btn-cfg-path').addEventListener('click', () => {
    if (!state.configOriginal || !state.configOriginal.config_path) return;
    copyText(state.configOriginal.config_path, 'CONFIG PATH');
    const badge = $('cfg-path-copy');
    const lbl = $('cfg-path-copy-lbl');
    if (badge && lbl) {
      badge.classList.add('copied');
      lbl.textContent = 'COPIED';
      clearTimeout(cfgPathCopyTimer);
      cfgPathCopyTimer = setTimeout(() => {
        badge.classList.remove('copied');
        lbl.textContent = 'COPY';
      }, 1400);
    }
  });
  $('filter-status').addEventListener('click', () => setAuthorFilter(null));

  document.querySelectorAll('.nav-tab').forEach((btn) => btn.addEventListener('click', () => switchView(btn.dataset.view)));
  document.querySelectorAll('.set-nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.settingsSection = btn.dataset.sec;
      document.querySelectorAll('.set-nav-btn').forEach((b) => b.classList.toggle('active', b === btn));
      renderSettingsPanel();
    });
  });
  $('settings-search').addEventListener('input', (e) => renderSettingsSearch(e.target.value));
  $('settings-search').addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (!settingsSearchRows.length) return;
      e.preventDefault();
      highlightSettingsSearch((settingsSearchIdx + (e.key === 'ArrowDown' ? 1 : -1) + settingsSearchRows.length) % settingsSearchRows.length);
      settingsSearchRows[settingsSearchIdx].scrollIntoView({ block: 'nearest' });
    } else if (e.key === 'Enter' && settingsSearchRows[settingsSearchIdx]) {
      e.preventDefault();
      settingsSearchRows[settingsSearchIdx].click();
    } else if (e.key === 'Escape' && $('settings-search').value) {
      e.preventDefault();
      e.stopPropagation();
      $('settings-search').value = '';
      renderSettingsSearch('');
    }
  });
  $('btn-settings-search-clear').addEventListener('click', () => {
    $('settings-search').value = '';
    renderSettingsSearch('');
    $('settings-search').focus();
  });

  $('subtab-episodes').addEventListener('click', () => setFeedMode('episodes'));
  $('subtab-dreams').addEventListener('click', () => setFeedMode('dreams'));
  $('subtab-chapters').addEventListener('click', () => setFeedMode('chapters'));
  $('subtab-raw').addEventListener('click', () => setFeedMode('raw'));
  $('kpi-btn-episodes').addEventListener('click', () => { switchView('chronicle'); setFeedMode('episodes'); });
  $('kpi-btn-chapters').addEventListener('click', () => { switchView('chronicle'); setFeedMode('chapters'); });
  $('kpi-btn-facts').addEventListener('click', () => switchView('memory'));
  $('kpi-btn-raw').addEventListener('click', () => { switchView('chronicle'); setFeedMode('raw'); });
  $('kpi-btn-links').addEventListener('click', () => switchView('graph'));
  $('kpi-btn-core').addEventListener('click', () => switchView('memory'));
  $('btn-hero-chain').addEventListener('click', () => switchView('ops'));
  $('btn-hero-chain').addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); switchView('ops'); }
  });
  $('btn-theme').addEventListener('click', toggleTheme);

  // Frameless window controls (minimise / maximize-restore / close + drag + macOS Cmd+W/M)
  (function initFramelessWindowControls() {
    const tauriWin = window.__TAURI__ && window.__TAURI__.window && window.__TAURI__.window.getCurrentWindow
      ? window.__TAURI__.window.getCurrentWindow()
      : null;
    const btnMin = $('btn-win-min');
    const btnMax = $('btn-win-max');
    const btnClose = $('btn-win-close');
    const splashMin = $('splash-win-min');
    const splashClose = $('splash-win-close');
    const maxIcon = $('icon-win-max');

    if (!tauriWin) {
      document.querySelectorAll('.win-controls, .win-sep, .splash-win-controls').forEach((n) => n.classList.add('hidden'));
      return;
    }

    const makeSvgNode = (tag, attrs) => {
      const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
      Object.entries(attrs).forEach(([k, v]) => node.setAttribute(k, String(v)));
      return node;
    };

    const syncMaxState = async () => {
      try {
        const isMax = await tauriWin.isMaximized();
        document.body.classList.toggle('win-maximized', Boolean(isMax));
        if (btnMax) btnMax.title = isMax ? 'Restore' : 'Maximize';
        if (maxIcon) {
          clear(maxIcon);
          if (isMax) {
            maxIcon.append(
              makeSvgNode('rect', { x: 1.5, y: 3.5, width: 7, height: 7 }),
              makeSvgNode('polyline', { points: '3.5,3.5 3.5,1.5 10.5,1.5 10.5,8.5 8.5,8.5' })
            );
          } else {
            maxIcon.append(makeSvgNode('rect', { x: 2, y: 2, width: 8, height: 8 }));
          }
        }
      } catch (_) {}
    };

    const doMin = () => { tauriWin.minimize().catch(() => {}); };
    const doMax = () => { tauriWin.toggleMaximize().then(syncMaxState).catch(() => {}); };
    const doClose = () => { tauriWin.close().catch(() => {}); };

    if (btnMin) btnMin.addEventListener('click', doMin);
    if (splashMin) splashMin.addEventListener('click', doMin);
    if (btnMax) btnMax.addEventListener('click', doMax);
    if (btnClose) btnClose.addEventListener('click', doClose);
    if (splashClose) splashClose.addEventListener('click', doClose);

    window.addEventListener('resize', () => { syncMaxState(); });
    syncMaxState();

    // Preserve macOS Cmd+W / Cmd+M shortcuts when OS decorations are disabled
    document.addEventListener('keydown', (e) => {
      if (!e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
      const k = (e.key || '').toLowerCase();
      if (k === 'w') {
        e.preventDefault();
        doClose();
      } else if (k === 'm') {
        e.preventDefault();
        doMin();
      }
    });
  })();
  $('search-idx-pill').addEventListener('click', (e) => {
    e.stopPropagation();
    openSpotlight();
  });
  $('btn-spot-embed-now').addEventListener('click', () => triggerEmbedMissing());
  $('btn-cmdk').addEventListener('click', openCmdk);
  $('btn-tray').addEventListener('click', (e) => {
    e.stopPropagation();
    closeActiveDropdown();
    const pop = $('tray-popover');
    const opening = pop.classList.contains('hidden');
    if (opening) renderTrayPopover();
    pop.classList.toggle('hidden');
  });
  document.addEventListener('click', (e) => {
    if (!(e.target instanceof Element && e.target.closest('.cselect-menu, .tag-combo'))) closeActiveDropdown();
    const pop = $('tray-popover');
    if (!pop.classList.contains('hidden') && !pop.contains(e.target)) {
      pop.classList.add('hidden');
    }
  });
  $('tray-act-start').addEventListener('click', () => { $('tray-popover').classList.add('hidden'); runDaemonControl('start'); });
  $('tray-act-restart').addEventListener('click', () => { $('tray-popover').classList.add('hidden'); runDaemonControl('restart'); });
  $('tray-act-stop').addEventListener('click', () => { $('tray-popover').classList.add('hidden'); runDaemonControl('stop'); });
  $('tray-act-verify').addEventListener('click', () => { $('tray-popover').classList.add('hidden'); switchView('ops'); runChainVerify({ skipRaw: true }); });
  $('tray-act-backup').addEventListener('click', () => { $('tray-popover').classList.add('hidden'); runBackupNow(); });
  $('tray-act-setup').addEventListener('click', () => openSetupWizard());
  $('btn-sleep-dry').addEventListener('click', () => runSleepNow(null, true));
  $('btn-sleep-now').addEventListener('click', () => runSleepNow(null, false));
  $('btn-ops-daemon-start').addEventListener('click', () => runDaemonControl('start'));
  $('btn-ops-daemon-restart').addEventListener('click', () => runDaemonControl('restart'));
  $('btn-ops-daemon-stop').addEventListener('click', () => runDaemonControl('stop'));
  $('btn-ops-doctor').addEventListener('click', () => runDoctor());
  // ---- AUTOMATIC APP UPDATER & RIGOROUS POST-UPDATE RECONCILIATION ----
  const updateOpen = () => !$('update-backdrop').classList.contains('hidden');
  const postUpdateOpen = () => !$('post-update-backdrop').classList.contains('hidden');

  function syncUpdatePill() {
    const btn = $('btn-update-avail');
    const info = state.updateInfo;
    if (!btn || !info || !info.update_available || !info.latest_version) {
      if (btn) btn.classList.add('hidden');
      syncSystemBadge();
      return;
    }
    $('update-pill-text').textContent = `v${info.current_version} → v${info.latest_version}`;
    btn.classList.remove('hidden');
    syncSystemBadge();
  }

  function renderReconcileSteps(steps) {
    const list = el('div', 'reconcile-list');
    steps.forEach((st) => {
      const row = el('div', `reconcile-row ${st.status || 'pending'}`);
      const badgeLabel = st.status === 'ok' ? 'PASS ✓'
        : st.status === 'warn' ? 'WARN'
          : st.status === 'error' ? 'FAIL'
            : st.status === 'skipped' ? 'SKIP' : 'READY';
      row.appendChild(el('span', `reconcile-badge ${st.status || 'pending'}`, badgeLabel));
      const right = el('div');
      right.appendChild(el('div', 'mono-strong', st.label));
      if (st.detail) right.appendChild(el('div', 'reconcile-detail', st.detail));
      row.appendChild(right);
      list.appendChild(row);
    });
    return list;
  }

  function closeUpdateModal() {
    if (state.updateInstalling) return;
    $('update-backdrop').classList.add('hidden');
  }

  function renderUpdateModal() {
    const info = state.updateInfo;
    if (!info) return;
    const isAvail = Boolean(info.update_available && info.latest_version);
    const isDev = !isAvail && Boolean(info.is_dev_ahead);
    const channel = (state.buildInfo && state.buildInfo.channel) || 'dev';
    const aheadTitle = channel === 'beta' ? 'BETA BUILD' : channel === 'nightly' ? 'NIGHTLY BUILD' : 'DEV BUILD';
    const aheadBadge = channel === 'beta' ? 'BETA' : channel === 'nightly' ? 'NIGHTLY' : 'DEV';
    const targetVer = info.latest_version || info.current_version;
    const pubDate = info.published_at ? fmtStamp(info.published_at, 'date') : '';

    $('update-modal-title').textContent = isAvail
      ? 'UPDATE AVAILABLE'
      : isDev
        ? aheadTitle
        : 'UP TO DATE';
    $('update-modal-meta-right').textContent = '';

    const body = $('update-modal-body');
    const leftActs = $('update-foot-left');
    const rightActs = $('update-foot-actions');
    clear(body); clear(leftActs); clear(rightActs);

    // Clean, unambiguous 3-state hero bar
    const hero = el('div', 'upd-hero' + (isDev ? ' dev' : ''));
    const hLeft = el('div', 'upd-hero-left');
    if (isAvail) {
      hLeft.appendChild(el('div', 'upd-hero-title', info.release_name || `Kiroku v${targetVer}`));
      const subBits = [];
      if (pubDate) subBits.push(`Published ${pubDate}`);
      if (info.installer_asset) {
        const mb = info.installer_asset.size_bytes > 0
          ? ` (${(info.installer_asset.size_bytes / (1024 * 1024)).toFixed(1)} MB)`
          : '';
        subBits.push(`${info.installer_asset.name}${mb}`);
      }
      if (subBits.length) hLeft.appendChild(el('div', 'upd-hero-sub', subBits.join(' · ')));
      hero.append(hLeft, el('span', 'upd-ver-badge', `v${info.current_version} → v${targetVer}`));
    } else if (isDev) {
      hLeft.appendChild(el('div', 'upd-hero-title', `Running v${info.current_version}`));
      const latestDesc = info.latest_version
        ? `Ahead of latest public release (v${info.latest_version}${pubDate ? ` · ${pubDate}` : ''})`
        : `Running ${channel} build`;
      hLeft.appendChild(el('div', 'upd-hero-sub', latestDesc));
      hero.append(hLeft, el('span', 'upd-ver-badge dev', aheadBadge));
    } else {
      hLeft.appendChild(el('div', 'upd-hero-title', `Kiroku Chronicle v${info.current_version}`));
      hLeft.appendChild(el('div', 'upd-hero-sub', `Latest public release${pubDate ? ` · Published ${pubDate}` : ''}`));
      hero.append(hLeft, el('span', 'upd-ver-badge', 'LATEST ✓'));
    }
    body.appendChild(hero);

    // Explicitly explain daemon skew only when running an unbundled/older server binary
    if (!isAvail && info.cli_version && info.cli_version !== info.current_version) {
      const skew = el('div', 'upd-skew-banner');
      skew.append(
        el('span', 'mono-strong', 'DAEMON SKEW'),
        el('span', '', `Installed daemon: v${info.cli_version} (desktop is v${info.current_version})`)
      );
      body.appendChild(skew);
    }

    if (info.error) {
      const errBox = el('div', 'ops-console fault');
      renderOpsConsoleHost(errBox, { title: 'RELEASE CHECK NOTICE', body: info.error, tone: 'fault' }, () => errBox.remove());
      body.appendChild(errBox);
    }

    // Show full Markdown changelog automatically when an update is available,
    // and keep Up-To-Date / Dev dialogs crisp & compact unless the user toggles release notes!
    if (isAvail || (state.updateShowNotes && info.changelog_md)) {
      if (!isAvail && info.latest_version) {
        body.appendChild(el('div', 'meta-k', `RELEASE NOTES · v${info.latest_version}`));
      }
      const logBox = el('div', 'upd-changelog');
      logBox.appendChild(renderSafeMarkdown(
        info.changelog_md || 'No release notes published for this tag yet.'
      ));
      body.appendChild(logBox);
    }

    if (state.updateInstallResult) {
      const res = state.updateInstallResult;
      if (res.steps && res.steps.length) body.appendChild(renderReconcileSteps(res.steps));
    }

    if (info.release_url) {
      const ghBtn = el('button', 'mini-btn', isDev ? 'GITHUB RELEASES ↗' : 'GITHUB RELEASE ↗');
      ghBtn.type = 'button';
      ghBtn.addEventListener('click', () => invoke('open_github_release_url', { url: info.release_url }).catch(reportFault('OPEN URL FAILED')));
      leftActs.appendChild(ghBtn);
    }
    if (!isAvail && info.changelog_md) {
      const notesBtn = el('button', 'mini-btn', state.updateShowNotes ? 'HIDE NOTES' : (isDev ? `v${targetVer} NOTES` : 'RELEASE NOTES'));
      notesBtn.type = 'button';
      notesBtn.addEventListener('click', () => {
        state.updateShowNotes = !state.updateShowNotes;
        renderUpdateModal();
      });
      leftActs.appendChild(notesBtn);
    }

    const closeBtn = el('button', isAvail ? 'mini-btn' : 'inv-btn', isAvail && !state.updateInstallResult ? 'CANCEL' : 'CLOSE');
    closeBtn.type = 'button';
    closeBtn.disabled = state.updateInstalling;
    closeBtn.addEventListener('click', closeUpdateModal);
    rightActs.appendChild(closeBtn);

    if (isAvail && info.tag_name) {
      const instBtn = el('button', 'inv-btn', state.updateInstalling ? 'INSTALLING…' : 'INSTALL UPDATE');
      instBtn.type = 'button';
      instBtn.disabled = state.updateInstalling;
      instBtn.addEventListener('click', () => {
        if (info.isPreview) {
          showToast(`Preview mode — ${info.tag_name} is not a published GitHub release yet.`);
          return;
        }
        runInstallAppUpdate(info.tag_name);
      });
      rightActs.appendChild(instBtn);
    }
  }

  function openUpdateModal() {
    state.updateShowNotes = false;
    closeActiveDropdown();
    closeCmdk();
    closeSpotlight();
    $('tray-popover').classList.add('hidden');
    $('update-backdrop').classList.remove('hidden');
    renderUpdateModal();
  }

  async function checkAppUpdateBackground() {
    try {
      const info = await invoke('check_app_update', { force: false });
      state.updateInfo = info;
      syncUpdatePill();
    } catch (_) { /* offline / silent background check */ }
  }

  async function checkAppUpdateAndOpen(force = true) {
    try {
      const info = await invoke('check_app_update', { force });
      state.updateInfo = info;
      state.updateInstallResult = null;
      syncUpdatePill();
      openUpdateModal();
    } catch (err) {
      reportFault('UPDATE CHECK FAILED')(err);
    }
  }

  async function runInstallAppUpdate(tag) {
    if (state.updateInstalling) return;
    state.updateInstalling = true;
    renderUpdateModal();
    try {
      const res = await invoke('install_app_update', { tag });
      state.updateInstallResult = res;
      showToast(res.summary, !res.ok);
    } catch (err) {
      state.updateInstallResult = {
        ok: false,
        tag,
        steps: [{ id: 'err', label: 'Install failed', status: 'error', detail: errText(err) }],
        summary: `Update failed: ${errText(err)}`,
      };
      reportFault('UPDATE INSTALL FAILED')(err);
    } finally {
      state.updateInstalling = false;
      renderUpdateModal();
    }
  }

  function previewUpdateModal() {
    if (!isDebugToolsEnabled()) return;
    const cur = (state.updateInfo && state.updateInfo.current_version) || '1.5.0';
    state.updateInfo = {
      current_version: cur,
      latest_version: '1.6.0',
      tag_name: 'v1.6.0',
      update_available: true,
      release_name: 'Kiroku v1.6.0 — Desktop Preview',
      published_at: new Date().toISOString(),
      changelog_md: [
        '## Highlights',
        '- **Native Auto-Updater & Post-Update Verification:** One-click SHA-256 verified desktop installs with deterministic post-upgrade daemon restart, `kiroku doctor`, chain verification, and harness skill/plugin sync.',
        '- **Live Socket Streaming (`daemon/subscribe`):** Instant UI refreshes when any lineage records episodes, consolidates chapters, or updates facts.',
        '- **Research Rigor Layer (Schema v5):** Opt-in epistemic badges, evidence genealogy overlay, and sleep drift/eureka cues.',
        '## Upgrade Safety',
        '- Sealed `chronicle.db` automatically snapshots to `backups/pre-migration/` before any schema migration.',
      ].join('\n'),
      release_url: 'https://github.com/GBMilady/kiroku/releases',
      installer_asset: { name: 'Kiroku-Chronicle_1.6.0_aarch64.dmg', download_url: '', size_bytes: 9_800_000, sha256_url: null },
      cli_version: (state.updateInfo && state.updateInfo.cli_version) || cur,
      isPreview: true,
    };
    state.updateInstallResult = null;
    syncUpdatePill();
    openUpdateModal();
  }

  function closePostUpdateModal(acknowledge = true) {
    if (state.postUpdateBusy) return;
    $('post-update-backdrop').classList.add('hidden');
    if (acknowledge) invoke('acknowledge_post_update').catch(() => {});
  }

  function renderPostUpdateModal() {
    const st = state.postUpdateState || { to_version: '1.5.0', from_version: null };
    $('post-update-versions').textContent = st.from_version
      ? `v${st.from_version} → v${st.to_version}`
      : `v${st.to_version}`;

    const body = $('post-update-body');
    const acts = $('post-update-actions');
    clear(body); clear(acts);

    if (st.cli_version && st.cli_version !== st.to_version) {
      const skew = el('div', 'upd-skew-banner');
      skew.append(
        el('span', 'mono-strong', 'VERSION SKEW'),
        el('span', '', `Desktop v${st.to_version} · Daemon v${st.cli_version} — update the Kiroku server binary so live IPC & schema features stay in sync.`)
      );
      body.appendChild(skew);
    }

    if (state.postUpdateResult) {
      const res = state.postUpdateResult;
      body.appendChild(renderReconcileSteps(res.steps || []));
      if (res.forensic_diff) {
        const fHost = el('div', 'ops-console fault');
        renderOpsConsoleHost(fHost, { title: 'FORENSIC TAMPER DIFF (READ-ONLY)', body: res.forensic_diff, tone: 'fault', isDiff: true }, () => fHost.remove());
        body.appendChild(fHost);
      }
    } else {
      body.appendChild(renderReconcileSteps([
        { id: 'daemon', label: 'Daemon binary & live IPC socket', status: 'pending', detail: 'Restarts shared daemon cleanly so live socket push & latest MCP tools are active.' },
        { id: 'doctor', label: 'Store, schema & ONNX health', status: 'pending', detail: 'Checks SQLite WAL, migrations, embeddings, backups, and locks.' },
        { id: 'integrity', label: 'Cryptographic seal chains', status: 'pending', detail: 'Verifies every per-lineage hash chain (read-only; forensic diff on anomaly).' },
        { id: 'harnesses', label: 'Harness skills, plugins & protocol', status: 'pending', detail: 'Syncs stock SKILL.md, Hermes plugins, and fenced protocol blocks while preserving custom skills.' },
      ]));
    }

    if (st.changelog_md) {
      const log = el('div', 'upd-changelog');
      log.appendChild(renderSafeMarkdown(st.changelog_md));
      body.appendChild(log);
    }

    const rerunBtn = el('button', 'mini-btn', state.postUpdateBusy ? 'VERIFYING…' : (state.postUpdateResult ? 'RE-RUN CHECKS' : 'RUN VERIFICATION'));
    rerunBtn.type = 'button';
    rerunBtn.disabled = state.postUpdateBusy;
    rerunBtn.addEventListener('click', () => runPostUpdateReconcile());

    const doneBtn = el('button', 'inv-btn', 'DONE');
    doneBtn.type = 'button';
    doneBtn.disabled = state.postUpdateBusy;
    doneBtn.addEventListener('click', () => closePostUpdateModal(true));

    acts.append(rerunBtn, doneBtn);
  }

  async function runPostUpdateReconcile() {
    if (state.postUpdateBusy) return;
    state.postUpdateBusy = true;
    renderPostUpdateModal();
    try {
      const res = await invoke('run_post_update_reconcile');
      state.postUpdateResult = res;
      showToast(res.summary, !res.ok);
      await refreshAll();
    } catch (err) {
      state.postUpdateResult = {
        ok: false,
        to_version: (state.postUpdateState && state.postUpdateState.to_version) || '1.5.0',
        steps: [{ id: 'err', label: 'Reconciliation failed', status: 'error', detail: errText(err) }],
        summary: `Post-update check failed: ${errText(err)}`,
      };
      reportFault('POST-UPDATE CHECK FAILED')(err);
    } finally {
      state.postUpdateBusy = false;
      renderPostUpdateModal();
    }
  }

  async function openPostUpdateModal(autoRun = true) {
    try {
      const st = await invoke('check_post_update_state');
      state.postUpdateState = st;
    } catch (_) {
      state.postUpdateState = { to_version: '1.5.0', from_version: null };
    }
    state.postUpdateResult = null;
    closeActiveDropdown();
    closeCmdk();
    closeSpotlight();
    $('tray-popover').classList.add('hidden');
    $('post-update-backdrop').classList.remove('hidden');
    renderPostUpdateModal();
    if (autoRun) runPostUpdateReconcile();
  }

  // ---- AVATAR IMAGE PICKER & SQUARE CROP / ZOOM EDITOR ----
  const AVATAR_STAGE_SIZE = 320;
  const AVATAR_CROP_SIZE = 256;
  const AVATAR_CROP_INSET = (AVATAR_STAGE_SIZE - AVATAR_CROP_SIZE) / 2;
  const AVATAR_MIN_ZOOM = 1;
  const AVATAR_MAX_ZOOM = 4;

  const avatarCrop = {
    agentId: null,
    img: null,
    fileName: '',
    baseScale: 1,
    zoom: 1,
    panX: 0,
    panY: 0,
    dragging: false,
    dragStartX: 0,
    dragStartY: 0,
    panStartX: 0,
    panStartY: 0,
    zoomDragging: false,
    saving: false,
    pendingAgentId: null,
  };

  const avatarCropOpen = () => !$('avatar-crop-backdrop').classList.contains('hidden');

  function clampAvatarPan() {
    if (!avatarCrop.img) return;
    const drawW = avatarCrop.img.naturalWidth * avatarCrop.baseScale * avatarCrop.zoom;
    const drawH = avatarCrop.img.naturalHeight * avatarCrop.baseScale * avatarCrop.zoom;
    const maxPanX = Math.max(0, (drawW - AVATAR_CROP_SIZE) / 2);
    const maxPanY = Math.max(0, (drawH - AVATAR_CROP_SIZE) / 2);
    avatarCrop.panX = Math.max(-maxPanX, Math.min(maxPanX, avatarCrop.panX));
    avatarCrop.panY = Math.max(-maxPanY, Math.min(maxPanY, avatarCrop.panY));
  }

  function setAvatarZoom(nextZoom, anchorX = AVATAR_STAGE_SIZE / 2, anchorY = AVATAR_STAGE_SIZE / 2) {
    if (!avatarCrop.img) return;
    const prevZoom = avatarCrop.zoom;
    const clamped = Math.max(AVATAR_MIN_ZOOM, Math.min(AVATAR_MAX_ZOOM, nextZoom));
    if (Math.abs(clamped - prevZoom) < 0.0005) return;
    const ratio = clamped / prevZoom;
    const relX = anchorX - AVATAR_STAGE_SIZE / 2 - avatarCrop.panX;
    const relY = anchorY - AVATAR_STAGE_SIZE / 2 - avatarCrop.panY;
    avatarCrop.zoom = clamped;
    avatarCrop.panX -= relX * (ratio - 1);
    avatarCrop.panY -= relY * (ratio - 1);
    clampAvatarPan();
    renderAvatarCropEditor();
  }

  function computeAvatarSourceRect() {
    const img = avatarCrop.img;
    const totalScale = avatarCrop.baseScale * avatarCrop.zoom;
    const cx = AVATAR_STAGE_SIZE / 2 + avatarCrop.panX;
    const cy = AVATAR_STAGE_SIZE / 2 + avatarCrop.panY;
    const imgLeft = cx - (img.naturalWidth * totalScale) / 2;
    const imgTop = cy - (img.naturalHeight * totalScale) / 2;
    const sx = (AVATAR_CROP_INSET - imgLeft) / totalScale;
    const sy = (AVATAR_CROP_INSET - imgTop) / totalScale;
    const sSize = AVATAR_CROP_SIZE / totalScale;
    return { sx, sy, sSize };
  }

  function renderAvatarCropEditor() {
    const canvas = $('avatar-crop-canvas');
    if (!canvas || !avatarCrop.img) return;
    const ctx = canvas.getContext('2d');
    const img = avatarCrop.img;
    const S = AVATAR_STAGE_SIZE;
    const C = AVATAR_CROP_SIZE;
    const I = AVATAR_CROP_INSET;

    ctx.clearRect(0, 0, S, S);
    ctx.fillStyle = state.theme === 'light' ? '#dedad0' : '#090d14';
    ctx.fillRect(0, 0, S, S);

    const totalScale = avatarCrop.baseScale * avatarCrop.zoom;
    const drawW = img.naturalWidth * totalScale;
    const drawH = img.naturalHeight * totalScale;
    const drawX = S / 2 + avatarCrop.panX - drawW / 2;
    const drawY = S / 2 + avatarCrop.panY - drawH / 2;
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(img, drawX, drawY, drawW, drawH);

    // Outer vignette mask outside the 1:1 crop frame
    ctx.fillStyle = state.theme === 'light' ? 'rgba(20, 25, 34, 0.56)' : 'rgba(6, 9, 15, 0.68)';
    ctx.fillRect(0, 0, S, I);
    ctx.fillRect(0, I + C, S, I);
    ctx.fillRect(0, I, I, C);
    ctx.fillRect(I + C, I, I, C);

    // Subtle rule-of-thirds grid while dragging
    const accent = getComputedStyle(document.documentElement).getPropertyValue('--cyan').trim() || '#24d2ee';
    if (avatarCrop.dragging) {
      ctx.strokeStyle = 'rgba(255, 255, 255, 0.22)';
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(I + C / 3, I); ctx.lineTo(I + C / 3, I + C);
      ctx.moveTo(I + (C * 2) / 3, I); ctx.lineTo(I + (C * 2) / 3, I + C);
      ctx.moveTo(I, I + C / 3); ctx.lineTo(I + C, I + C / 3);
      ctx.moveTo(I, I + (C * 2) / 3); ctx.lineTo(I + C, I + (C * 2) / 3);
      ctx.stroke();
    }

    // Crisp 1px crop frame + corner brackets
    ctx.strokeStyle = accent;
    ctx.lineWidth = 1;
    ctx.strokeRect(I + 0.5, I + 0.5, C - 1, C - 1);
    const arm = 14;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(I, I + arm); ctx.lineTo(I, I); ctx.lineTo(I + arm, I);
    ctx.moveTo(I + C - arm, I); ctx.lineTo(I + C, I); ctx.lineTo(I + C, I + arm);
    ctx.moveTo(I, I + C - arm); ctx.lineTo(I, I + C); ctx.lineTo(I + arm, I + C);
    ctx.moveTo(I + C - arm, I + C); ctx.lineTo(I + C, I + C); ctx.lineTo(I + C, I + C - arm);
    ctx.stroke();

    // Update live 64 / 36 / 24 px square previews
    const { sx, sy, sSize } = computeAvatarSourceRect();
    [64, 36, 24].forEach((sz) => {
      const pc = $(`avatar-prev-${sz}`);
      if (!pc) return;
      const pctx = pc.getContext('2d');
      pctx.clearRect(0, 0, sz, sz);
      pctx.imageSmoothingEnabled = true;
      pctx.imageSmoothingQuality = 'high';
      pctx.drawImage(img, sx, sy, sSize, sSize, 0, 0, sz, sz);
    });

    // Update custom cyber-mil zoom bar
    const norm = (avatarCrop.zoom - AVATAR_MIN_ZOOM) / (AVATAR_MAX_ZOOM - AVATAR_MIN_ZOOM);
    const pct = `${(norm * 100).toFixed(2)}%`;
    $('avatar-zoom-fill').style.width = pct;
    $('avatar-zoom-thumb').style.left = pct;
    $('avatar-zoom-val').textContent = `${avatarCrop.zoom.toFixed(2)}×`;
    $('avatar-zoom-track').setAttribute('aria-valuenow', String(Math.round(avatarCrop.zoom * 100)));
  }

  function closeAvatarCropper() {
    if (avatarCrop.saving) return;
    $('avatar-crop-backdrop').classList.add('hidden');
    avatarCrop.img = null;
    avatarCrop.agentId = null;
    avatarCrop.dragging = false;
    avatarCrop.zoomDragging = false;
    $('avatar-crop-stage').classList.remove('dragging');
  }

  function loadAvatarDataUriForCrop(agentId, dataUri, fileName) {
    const img = new Image();
    img.onload = () => {
      if (!img.naturalWidth || !img.naturalHeight) {
        showToast('Could not read image dimensions.', true);
        return;
      }
      avatarCrop.agentId = agentId;
      avatarCrop.img = img;
      avatarCrop.fileName = fileName || 'image';
      avatarCrop.baseScale = Math.max(AVATAR_CROP_SIZE / img.naturalWidth, AVATAR_CROP_SIZE / img.naturalHeight);
      avatarCrop.zoom = 1;
      avatarCrop.panX = 0;
      avatarCrop.panY = 0;
      avatarCrop.saving = false;
      $('avatar-crop-agent').textContent = agentId.toUpperCase();
      if ($('avatar-crop-src')) $('avatar-crop-src').textContent = `${img.naturalWidth}×${img.naturalHeight}`;
      $('avatar-crop-save').disabled = false;
      $('avatar-crop-save').textContent = 'SAVE AVATAR';
      closeActiveDropdown();
      closeCmdk();
      closeSpotlight();
      $('avatar-crop-backdrop').classList.remove('hidden');
      renderAvatarCropEditor();
    };
    img.onerror = () => showToast('Failed to decode selected image.', true);
    img.src = dataUri;
  }

  async function openAvatarPicker(agentId) {
    avatarCrop.pendingAgentId = agentId;
    try {
      const picked = await invoke('pick_avatar_image_file');
      if (picked && picked.data_uri) {
        loadAvatarDataUriForCrop(agentId, picked.data_uri, picked.file_name);
      }
    } catch (err) {
      reportFault('AVATAR PICK FAILED')(err);
    }
  }

  function loadAvatarFileForCrop(agentId, file) {
    if (!file) return;
    const extOk = /\.(png|jpe?g|webp|gif)$/i.test(file.name || '');
    const mimeOk = /^image\/(png|jpeg|webp|gif)$/i.test(file.type || '');
    if (!mimeOk && !extOk) {
      showToast('Choose a PNG, JPEG, WebP, or GIF image.', true);
      return;
    }
    if (file.size > 12 * 1024 * 1024) {
      showToast('Source image is larger than 12 MB.', true);
      return;
    }
    const reader = new FileReader();
    reader.onload = () => loadAvatarDataUriForCrop(agentId, reader.result, file.name);
    reader.onerror = () => showToast('Failed to read selected file.', true);
    reader.readAsDataURL(file);
  }

  async function saveCroppedAvatar() {
    if (!avatarCrop.img || !avatarCrop.agentId || avatarCrop.saving) return;
    avatarCrop.saving = true;
    const saveBtn = $('avatar-crop-save');
    saveBtn.disabled = true;
    saveBtn.textContent = 'SAVING…';
    try {
      const out = document.createElement('canvas');
      out.width = 256;
      out.height = 256;
      const octx = out.getContext('2d');
      octx.imageSmoothingEnabled = true;
      octx.imageSmoothingQuality = 'high';
      const { sx, sy, sSize } = computeAvatarSourceRect();
      octx.drawImage(avatarCrop.img, sx, sy, sSize, sSize, 0, 0, 256, 256);
      const dataUrl = out.toDataURL('image/png');
      const aid = avatarCrop.agentId;
      const res = await invoke('save_agent_avatar', { agentId: aid, pngBase64: dataUrl });
      if (state.configDraft) {
        state.configDraft.avatars = setPairEntry(state.configDraft.avatars, aid, res.path);
      }
      const existing = state.agentIdentities[aid] || { agent_id: aid };
      state.agentIdentities[aid] = {
        ...existing,
        avatar_data_uri: res.data_uri,
        avatar_source: 'config',
      };
      avatarCrop.saving = false;
      avatarRev += 1;
      closeAvatarCropper();
      renderSettingsPanel();
      renderSettingsDiff();
      mountWizardControls();
      if (state.overview) renderLineageBars(state.overview.lineages, { forceAvatar: true });
      renderFeed();
      if (state.coreSections.length) renderCoreTabs({ force: true });
      if (state.hubs.length) renderHubList({ force: true });
      if (state.graphDetailNode) showGraphNodeDetail(state.graphDetailNode);
      renderOps({ force: true });
      showToast(`Saved ${aid.toUpperCase()} avatar (click SAVE & RELOAD to pin in config.toml)`);
    } catch (err) {
      avatarCrop.saving = false;
      saveBtn.disabled = false;
      saveBtn.textContent = 'SAVE AVATAR';
      reportFault('AVATAR SAVE FAILED')(err);
    }
  }

  async function resetAgentAvatar(agentId) {
    try {
      await invoke('remove_agent_avatar', { agentId });
      if (state.configDraft) {
        state.configDraft.avatars = (state.configDraft.avatars || []).filter(([k]) => k.toLowerCase() !== agentId.toLowerCase());
      }
      const ids = await invoke('get_agent_identities');
      state.agentIdentities = {};
      ids.forEach((it) => { state.agentIdentities[(it.agent_id || '').toLowerCase()] = it; });
      avatarRev += 1;
      renderSettingsPanel();
      renderSettingsDiff();
      mountWizardControls();
      if (state.overview) renderLineageBars(state.overview.lineages, { forceAvatar: true });
      renderFeed();
      if (state.coreSections.length) renderCoreTabs({ force: true });
      if (state.hubs.length) renderHubList({ force: true });
      if (state.graphDetailNode) showGraphNodeDetail(state.graphDetailNode);
      renderOps({ force: true });
      showToast(`Reset ${agentId.toUpperCase()} avatar to auto-detected default`);
    } catch (err) {
      reportFault('AVATAR RESET FAILED')(err);
    }
  }

  $('avatar-file-input').addEventListener('change', (e) => {
    const file = e.target.files && e.target.files[0];
    const targetId = avatarCrop.pendingAgentId || avatarCrop.agentId;
    if (file && targetId) loadAvatarFileForCrop(targetId, file);
  });

  (() => {
    const stage = $('avatar-crop-stage');
    stage.addEventListener('pointerdown', (e) => {
      if (!avatarCrop.img) return;
      avatarCrop.dragging = true;
      avatarCrop.dragStartX = e.clientX;
      avatarCrop.dragStartY = e.clientY;
      avatarCrop.panStartX = avatarCrop.panX;
      avatarCrop.panStartY = avatarCrop.panY;
      stage.classList.add('dragging');
      stage.setPointerCapture(e.pointerId);
      renderAvatarCropEditor();
    });
    stage.addEventListener('pointermove', (e) => {
      if (!avatarCrop.dragging) return;
      avatarCrop.panX = avatarCrop.panStartX + (e.clientX - avatarCrop.dragStartX);
      avatarCrop.panY = avatarCrop.panStartY + (e.clientY - avatarCrop.dragStartY);
      clampAvatarPan();
      renderAvatarCropEditor();
    });
    const endDrag = () => {
      if (!avatarCrop.dragging) return;
      avatarCrop.dragging = false;
      stage.classList.remove('dragging');
      renderAvatarCropEditor();
    };
    stage.addEventListener('pointerup', endDrag);
    stage.addEventListener('pointercancel', endDrag);
    stage.addEventListener('wheel', (e) => {
      if (!avatarCrop.img) return;
      e.preventDefault();
      const rect = stage.getBoundingClientRect();
      const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
      setAvatarZoom(avatarCrop.zoom * factor, e.clientX - rect.left, e.clientY - rect.top);
    }, { passive: false });

    const track = $('avatar-zoom-track');
    const zoomFromClientX = (clientX) => {
      const r = track.getBoundingClientRect();
      const norm = Math.max(0, Math.min(1, (clientX - r.left) / Math.max(1, r.width)));
      setAvatarZoom(AVATAR_MIN_ZOOM + norm * (AVATAR_MAX_ZOOM - AVATAR_MIN_ZOOM));
    };
    track.addEventListener('pointerdown', (e) => {
      avatarCrop.zoomDragging = true;
      track.setPointerCapture(e.pointerId);
      zoomFromClientX(e.clientX);
    });
    track.addEventListener('pointermove', (e) => {
      if (avatarCrop.zoomDragging) zoomFromClientX(e.clientX);
    });
    const endZoom = () => { avatarCrop.zoomDragging = false; };
    track.addEventListener('pointerup', endZoom);
    track.addEventListener('pointercancel', endZoom);
    track.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowRight' || e.key === 'ArrowUp') { e.preventDefault(); setAvatarZoom(avatarCrop.zoom + 0.15); }
      else if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') { e.preventDefault(); setAvatarZoom(avatarCrop.zoom - 0.15); }
    });
  })();

  $('avatar-zoom-out').addEventListener('click', () => setAvatarZoom(avatarCrop.zoom - 0.25));
  $('avatar-zoom-in').addEventListener('click', () => setAvatarZoom(avatarCrop.zoom + 0.25));
  $('avatar-crop-center').addEventListener('click', () => {
    avatarCrop.zoom = 1;
    avatarCrop.panX = 0;
    avatarCrop.panY = 0;
    renderAvatarCropEditor();
  });
  $('avatar-crop-rechoose').addEventListener('click', () => {
    if (avatarCrop.agentId) openAvatarPicker(avatarCrop.agentId);
  });
  $('avatar-crop-cancel').addEventListener('click', closeAvatarCropper);
  $('avatar-crop-save').addEventListener('click', saveCroppedAvatar);
  $('avatar-crop-backdrop').addEventListener('click', (e) => {
    if (e.target === $('avatar-crop-backdrop')) closeAvatarCropper();
  });

  $('btn-update-avail').addEventListener('click', () => openUpdateModal());
  $('update-backdrop').addEventListener('click', (e) => { if (e.target === $('update-backdrop')) closeUpdateModal(); });
  $('reembed-backdrop').addEventListener('click', (e) => { if (e.target === $('reembed-backdrop')) closeReembedModal(); });
  $('post-update-backdrop').addEventListener('click', (e) => { if (e.target === $('post-update-backdrop')) closePostUpdateModal(true); });
  $('report-backdrop').addEventListener('click', (e) => { if (e.target === $('report-backdrop')) closeReportModal(); });
  if ($('hmac-backdrop')) $('hmac-backdrop').addEventListener('click', (e) => { if (e.target === $('hmac-backdrop')) closeHmacProvisionModal(); });

  $('btn-verify-chain').addEventListener('click', () => runChainVerify({ skipRaw: true }));
  $('btn-chain-inspect').addEventListener('click', () => openTamperDiffModal(state.verifyResult));
  let dbPathCopyTimer = null;
  $('btn-ops-db-path').addEventListener('click', () => {
    const rawDb = state.overview && state.overview.db_path;
    if (!rawDb) return;
    copyText(rawDb, 'DATABASE PATH');
    const badge = $('ops-db-copy');
    const lbl = $('ops-db-copy-lbl');
    if (badge && lbl) {
      badge.classList.add('copied');
      lbl.textContent = 'COPIED';
      clearTimeout(dbPathCopyTimer);
      dbPathCopyTimer = setTimeout(() => {
        badge.classList.remove('copied');
        lbl.textContent = 'COPY';
      }, 1400);
    }
  });
  $('btn-ops-backup').addEventListener('click', () => runBackupNow());
  $('btn-apply-mcp').addEventListener('click', () => applySelectedHarnessMcp());
  $('btn-sync-harnesses').addEventListener('click', () => runSyncHarnesses(true));
  $('btn-open-setup').addEventListener('click', () => openSetupWizard());
  $('btn-fault-setup').addEventListener('click', () => openSetupWizard('choose'));
  $('setup-backdrop').addEventListener('click', (e) => { if (e.target === $('setup-backdrop')) closeSetupWizard(); });
  document.querySelectorAll('.setup-step').forEach((btn) => btn.addEventListener('click', () => {
    if (state.setup.busy || btn.disabled) return;
    const st = state.setup.status;
    if (!isFreshPreviewMode() && st && !st.db_exists && (btn.dataset.step === 'harnesses' || btn.dataset.step === 'backfill' || btn.dataset.step === 'finish')) {
      return;
    }
    state.setup.step = btn.dataset.step;
    $('setup-body').scrollTop = 0;
    renderSetupWizard();
    if (btn.dataset.step === 'choose') requestAnimationFrame(drawSetupChoiceCanvases);
  }));

  $('cmdk-backdrop').addEventListener('click', (e) => { if (e.target === $('cmdk-backdrop')) closeCmdk(); });
  $('btn-cmdk-clear').addEventListener('click', () => { $('cmdk-input').value = ''; renderCmdk(''); $('cmdk-input').focus(); });
  $('cmdk-input').addEventListener('input', (e) => renderCmdk(e.target.value));
  $('cmdk-input').addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (!cmdkRows.length) return;
      highlightCmdk((cmdkIdx + (e.key === 'ArrowDown' ? 1 : -1) + cmdkRows.length) % cmdkRows.length);
      cmdkRows[cmdkIdx].scrollIntoView({ block: 'nearest' });
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (cmdkRows[cmdkIdx]) cmdkRows[cmdkIdx].click();
    } else if (e.key === 'Tab') {
      e.preventDefault(); // the palette is modal
    }
  });

  $('btn-copy-cmd').addEventListener('click', () => { const h = selectedHarness(); if (h) copyText(buildHarnessPreview(h).command, 'COMMAND'); });
  $('btn-copy-cfg').addEventListener('click', () => { const h = selectedHarness(); if (h) copyText(buildHarnessPreview(h).config, 'CONFIG'); });
  const resetConfigDraft = () => {
    if (!state.configOriginal) return;
    state.pendingElevatedConfirm = false;
    state.configDraft = JSON.parse(JSON.stringify(state.configOriginal));
    if (state.view === 'dreaming') renderDreaming();
    renderSettingsPanel();
    renderSettingsDiff();
  };
  $('btn-reset-cfg').addEventListener('click', resetConfigDraft);
  $('btn-dream-reset').addEventListener('click', resetConfigDraft);
  $('btn-dream-open-diff').addEventListener('click', () => switchView('settings'));
  $('btn-dream-save').addEventListener('click', () => saveStagedConfig());
  $('btn-save-cfg').addEventListener('click', () => saveStagedConfig());
  $('btn-settings-to-dreaming').addEventListener('click', () => switchView('dreaming'));
  // The diff, not a pasteable block: a second [table] in config.toml would be a parse error.
  $('btn-copy-diff').addEventListener('click', () => copyText([...$('settings-diff-body').children].map((n) => n.textContent).join('\n'), 'DIFF'));

  $('btn-open-graph').addEventListener('click', openSelectedInGraph);
  $('btn-copy-id').addEventListener('click', () => { const item = readerItem(); if (item) copyText(item.id, item.id); });
  if ($('refresh-btn')) $('refresh-btn').addEventListener('click', refreshAll);
  $('btn-fault-retry').addEventListener('click', () => refreshAll());
  if ($('btn-fault-start-daemon')) {
    $('btn-fault-start-daemon').addEventListener('click', async () => {
      state.userStoppedDaemon = false;
      const b = $('btn-fault-start-daemon');
      const action = b.dataset.action === 'restart' ? 'restart' : 'start';
      b.disabled = true;
      b.textContent = action === 'restart' ? 'RESTARTING DAEMON…' : 'STARTING DAEMON…';
      try {
        await runDaemonControl(action);
      } finally {
        b.disabled = false;
        b.textContent = b.dataset.action === 'restart' ? '↻ RESTART DAEMON' : '▶ START DAEMON';
      }
    });
  }

  $('boot-splash').addEventListener('click', () => {
    if (bootSplash.holdInteractive || !bootSplash.dataReady) return;
    if (performance.now() - bootSplash.startedAt > 220) dismissBootSplash(true);
  });

  const hasBlockingModal = () => (
    setupOpen() || hmacOpen() || updateOpen() || reembedOpen() || postUpdateOpen() || reportOpen() || avatarCropOpen()
  );

  window.addEventListener('keydown', (e) => {
    if (recordingKeybindId) {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') {
        recordingKeybindId = null;
        renderSettingsPanel();
        return;
      }
      if ((e.key === 'Backspace' || e.key === 'Delete') && !e.metaKey && !e.ctrlKey && !e.altKey) {
        const id = recordingKeybindId;
        recordingKeybindId = null;
        setKeybind(id, '');
        return;
      }
      const combo = normalizeEventCombo(e);
      if (combo) {
        const id = recordingKeybindId;
        recordingKeybindId = null;
        setKeybind(id, combo);
      }
      return;
    }
    if (bootSplash.active && !bootSplash.exiting && e.key === 'Escape' && bootSplash.previewMode && !bootSplash.inSplashOnboarding) {
      e.preventDefault();
      dismissBootSplash(true);
      return;
    }
    if (bootSplash.active && !bootSplash.exiting && !bootSplash.holdInteractive && bootSplash.dataReady && (e.key === 'Escape' || e.key === 'Enter' || e.key === ' ')) {
      if (performance.now() - bootSplash.startedAt > 220) {
        e.preventDefault();
        dismissBootSplash(true);
        return;
      }
    }
    if (bootSplash.active) {
      if (bootSplash.inSplashOnboarding && e.key === 'Escape') {
        if (activeDropdownCloser) closeActiveDropdown();
        else if (setupOpen()) closeSetupWizard();
      }
      return;
    }
    const inInput = document.activeElement && (document.activeElement.tagName === 'INPUT' || document.activeElement.tagName === 'TEXTAREA');
    const blockingModal = hasBlockingModal();
    const anyModal = cmdkOpen() || spotOpen() || blockingModal;
    const hasMod = e.metaKey || e.ctrlKey || e.altKey;

    if (matchesKeybind(e, 'cmdk') && !blockingModal && (hasMod || (!inInput && !anyModal))) {
      e.preventDefault();
      if (cmdkOpen()) closeCmdk(); else openCmdk();
      return;
    }
    if (matchesKeybind(e, 'spotlight_mod') && !blockingModal && (hasMod || (!inInput && !anyModal))) {
      e.preventDefault();
      openSpotlight();
      return;
    }
    if (matchesKeybind(e, 'toggle_theme') && (hasMod || (!inInput && !anyModal))) {
      e.preventDefault();
      toggleTheme();
      return;
    }
    if (matchesKeybind(e, 'refresh') && (hasMod || (!inInput && !anyModal))) {
      e.preventDefault();
      refreshAll();
      return;
    }
    if (e.key === 'Escape') { // peel one layer at a time
      const tray = $('tray-popover');
      if (activeDropdownCloser) closeActiveDropdown();
      else if (hmacOpen()) closeHmacProvisionModal();
      else if (avatarCropOpen()) closeAvatarCropper();
      else if (reportOpen()) closeReportModal();
      else if (updateOpen()) closeUpdateModal();
      else if (reembedOpen()) closeReembedModal();
      else if (postUpdateOpen()) closePostUpdateModal(true);
      else if (cmdkOpen()) closeCmdk();
      else if (spotOpen()) closeSpotlight();
      else if (setupOpen()) closeSetupWizard();
      else if (!tray.classList.contains('hidden')) tray.classList.add('hidden');
      else if (inInput) document.activeElement.blur();
      return;
    }
    if (inInput || anyModal) return;
    if (matchesKeybind(e, 'spotlight')) { e.preventDefault(); openSpotlight(); return; }
    const inFeed = $('episode-list').contains(document.activeElement);
    if (matchesKeybind(e, 'view_chronicle')) { e.preventDefault(); switchView('chronicle'); }
    else if (matchesKeybind(e, 'view_graph')) { e.preventDefault(); switchView('graph'); }
    else if (matchesKeybind(e, 'view_memory')) { e.preventDefault(); switchView('memory'); }
    else if (matchesKeybind(e, 'view_dreaming')) { e.preventDefault(); switchView('dreaming'); }
    else if (matchesKeybind(e, 'view_ops')) { e.preventDefault(); switchView('ops'); }
    else if (matchesKeybind(e, 'view_settings')) { e.preventDefault(); switchView('settings'); }
    else if (matchesKeybind(e, 'open_graph')) { e.preventDefault(); openSelectedInGraph(); }
    else if (state.view === 'chronicle' && (matchesKeybind(e, 'feed_next') || matchesKeybind(e, 'feed_prev')
      || (!hasMod && inFeed && (e.key === 'ArrowDown' || e.key === 'ArrowUp')))) {
      e.preventDefault();
      const rows = visibleRows();
      if (!rows.length) return;
      const cur = readerItem();
      const curIdx = rows.findIndex((r) => cur && r.id === cur.id);
      const step = (matchesKeybind(e, 'feed_next') || e.key === 'ArrowDown') ? 1 : -1;
      const nextIdx = Math.max(0, Math.min(rows.length - 1, curIdx + step));
      selectRow(rows[nextIdx]);
      const rowEl = $('episode-list').children[nextIdx];
      if (rowEl) {
        if (inFeed) rowEl.focus({ preventScroll: true });
        rowEl.scrollIntoView({ block: 'nearest' });
      }
    }
  });

  window.addEventListener('focus', () => setWindowActiveState(true, { recover: true }));
  window.addEventListener('blur', () => setWindowActiveState(false));
  document.addEventListener('visibilitychange', () => {
    setWindowActiveState(!document.hidden && (typeof document.hasFocus === 'function' ? document.hasFocus() : true), {
      recover: !document.hidden,
    });
  });

  window.addEventListener('resize', () => {
    closeActiveDropdown();
    if (bootSplash.active) {
      bootSplash.drawnStatic = false;
      drawBootSplash3D(performance.now());
    }
    if (state.view === 'graph' && !state.graph3dMode && !state.graphAllMode && state.graph) renderCausalGraph2D();
  });

  // Live push events from the backend daemon Unix socket (`daemon/subscribe`) & native OS tray menu
  let liveRefreshTimer = null;
  function wireTauriEvents() {
    const tauriEv = window.__TAURI__ && window.__TAURI__.event;
    if (!tauriEv || typeof tauriEv.listen !== 'function') return;
    tauriEv.listen('kiroku-live-event', ({ payload }) => {
      if (!payload) return;
      const nowOnline = Boolean(payload.daemon_online);
      const wasOnline = state.lastDaemonOnline;
      state.lastDaemonOnline = nowOnline;
      if (state.ops) {
        state.ops.daemon_socket_present = nowOnline;
        state.ops.daemon_pid = payload.daemon_pid || null;
      }
      syncFooterDaemon(nowOnline, payload.daemon_pid || null);
      syncSystemBadge();
      const trayPop = $('tray-popover');
      if (trayPop && !trayPop.classList.contains('hidden')) renderTrayPopover();
      if (payload.kind === 'chronicle_changed') {
        clearTimeout(liveRefreshTimer);
        liveRefreshTimer = setTimeout(() => {
          if (bootSplash.active) {
            state._pendingSplashRefresh = true;
          } else {
            // refreshAll() already fetches get_index_progress inside loadOverview() — no duplicate index poll!
            refreshAll({ background: true });
          }
        }, 420);
      } else if (payload.kind === 'daemon_status') {
        if (nowOnline && (wasOnline === false || !state.overview)) {
          refreshAll({ background: Boolean(state.overview) });
        } else if (state.view === 'ops') {
          renderOps({ live: true });
        }
      }
    }).catch(() => {});

    tauriEv.listen('kiroku-tray-action', ({ payload }) => {
      if (payload === 'restart_daemon') runDaemonControl('restart');
      else if (payload === 'verify_chain') { switchView('ops'); runChainVerify({ skipRaw: true }); }
      else if (payload === 'run_backup') runBackupNow();
    }).catch(() => {});

    tauriEv.listen('kiroku-model-download-progress', ({ payload }) => {
      if (!payload || !payload.preset) return;
      state.embedderDownloadProgress = payload;
      if (state.view === 'settings' && state.settingsSection === 'watcher') {
        if (!patchEmbedDownloadProgress(payload, $('settings-main'))) renderSettingsPanel();
      }
      if (setupOpen()) {
        if (!patchEmbedDownloadProgress(payload, $('setup-body'))) renderSetupWizard();
      }
    }).catch(() => {});

    tauriEv.listen('kiroku-window-focus', ({ payload }) => {
      setWindowActiveState(Boolean(payload), { recover: Boolean(payload) });
    }).catch(() => {});

    tauriEv.listen('kiroku-os-theme-changed', ({ payload }) => {
      if (!payload) return;
      if (payload.os_app_theme) state.osAppTheme = payload.os_app_theme;
      if (payload.os_tray_theme) state.osTrayTheme = payload.os_tray_theme;
      if (state.themePref === 'system' && applyTheme(resolveEffectiveTheme('system'))) {
        redrawThemedSurfaces();
      } else if (state.view === 'settings' && state.settingsSection === 'general') {
        renderSettingsPanel();
      }
    }).catch(() => {});

    tauriEv.listen('boot_progress', ({ payload }) => {
      if (payload && typeof state._onBootProgress === 'function') {
        state._onBootProgress(payload);
      }
    }).catch(() => {});
  }

  (async function boot() {
    loadKeybinds();
    syncKeybindHints();
    syncSettingsNavBadges();
    try {
      const saved = localStorage.getItem('kiroku.theme');
      state.themePref = (saved === 'light' || saved === 'dark' || saved === 'system') ? saved : 'system';
    } catch (_) {
      state.themePref = 'system';
    }
    try {
      const rawGp = localStorage.getItem('kiroku.graph.prefs');
      if (rawGp) {
        const gp = JSON.parse(rawGp);
        if (typeof gp.dim3d === 'boolean') state.graph3dMode = gp.dim3d;
        if (typeof gp.allMode === 'boolean') state.graphAllMode = gp.allMode;
        if (Number.isInteger(gp.maxHops) && gp.maxHops >= 1 && gp.maxHops <= 4) state.graphMaxHops = gp.maxHops;
        if (typeof gp.evidence === 'boolean') {
          state.evidenceOverlay = gp.evidence;
          state.evidenceOverlayTouched = true;
        }
      }
    } catch (_) { /* ignore malformed graph prefs */ }
    if (window.matchMedia) {
      const mq = window.matchMedia('(prefers-color-scheme: dark)');
      state.osAppTheme = mq.matches ? 'dark' : 'light';
      state.osTrayTheme = state.osAppTheme;
      const onMqChange = (ev) => {
        state.osAppTheme = ev.matches ? 'dark' : 'light';
        if (state.themePref === 'system' && applyTheme(resolveEffectiveTheme('system'))) {
          redrawThemedSurfaces();
        }
      };
      if (typeof mq.addEventListener === 'function') mq.addEventListener('change', onMqChange);
    }
    applyTheme(resolveEffectiveTheme(state.themePref));

    // Hydrate native OS appearance prefs BEFORE first paint (tight 80ms cap) so dark/light never snaps mid-splash!
    const appearanceBoot = invoke('get_appearance_prefs').then((snap) => {
      if (!snap) return;
      state.themePref = snap.ui_theme || state.themePref;
      state.trayStyle = snap.tray_style || 'monochrome';
      state.trayMode = snap.tray_mode || 'system';
      state.osAppTheme = snap.os_app_theme || state.osAppTheme;
      state.osTrayTheme = snap.os_tray_theme || state.osTrayTheme;
      state.platform = snap.platform || 'macos';
      if (applyTheme(resolveEffectiveTheme(state.themePref))) redrawThemedSurfaces();
      else if (state.view === 'settings' && state.settingsSection === 'general') renderSettingsPanel();
    }).catch(() => {});
    await Promise.race([appearanceBoot, new Promise((resolve) => setTimeout(resolve, 80))]);

    invoke('get_autostart_status').then((st) => {
      if (!st) return;
      state.autostart = st;
      if (state.view === 'settings' && state.settingsSection === 'general') renderSettingsPanel();
    }).catch(() => {});
    wireGraphControls();
    mountRetiredToggle();
    renderSpotKinds();
    wireTauriEvents();

    const shortenSplashPath = (p) => {
      const s = String(p || '');
      if (!s) return '—';
      return s.replace(/^\/(?:Users|home)\/[^/]+/, '~');
    };

    const setBootBar = ({ visible = true, pct = 0, active = false, done = false } = {}) => {
      const track = document.querySelector('.boot-track');
      const bar = $('boot-bar');
      if (track) track.classList.toggle('hidden', !visible);
      if (bar) {
        const clamped = Math.max(0, Math.min(100, Number(pct) || 0));
        bootSplash.realPct = clamped;
        bar.style.width = `${clamped}%`;
        bar.classList.toggle('shimmer', Boolean(active && !done));
        bar.classList.toggle('done', Boolean(done));
      }
    };

    const setBootSeq = ({
      showBox = true,
      title = '',
      badge = '',
      badgeCls = 'cyan',
      bar = null,
      steps = [],
      errorDetail = '',
      actions = [],
      hold = false,
    }) => {
      bootSplash.holdInteractive = hold;
      const splashEl = $('boot-splash');
      const centerEl = splashEl && splashEl.querySelector('.boot-center');
      const seqEl = $('boot-seq');
      if (splashEl) splashEl.classList.toggle('holding', hold);
      if (centerEl) centerEl.classList.toggle('interactive', hold);
      if (bar !== null) setBootBar(bar);
      if (seqEl) {
        seqEl.classList.toggle('hidden', !showBox);
        seqEl.classList.remove('tone-ok', 'tone-warn', 'tone-err');
        if (badgeCls === 'ok' || badgeCls === 'warn' || badgeCls === 'err') {
          seqEl.classList.add(`tone-${badgeCls}`);
        }
      }
      if (!showBox) return;

      if ($('boot-seq-hd-left')) $('boot-seq-hd-left').textContent = title;
      const bEl = $('boot-seq-badge');
      if (bEl) {
        bEl.textContent = badge;
        bEl.className = `boot-seq-badge ${badgeCls}`;
      }
      const host = $('boot-seq-steps');
      if (host) {
        clear(host);
        steps.forEach(([_num, lbl, val, cls, detail]) => {
          const row = el('div', 'boot-step');
          const main = el('div', 'boot-step-main');
          main.appendChild(el('span', 'boot-step-lbl' + (cls === 'dim' ? ' dim' : ''), lbl));
          if (detail) main.appendChild(el('span', 'boot-step-detail', detail));
          row.append(
            main,
            el('span', `boot-step-val ${cls}`, val)
          );
          host.appendChild(row);
        });
        if (errorDetail) {
          host.appendChild(el('div', 'boot-seq-err', errorDetail));
        }
      }
      const foot = $('boot-seq-foot');
      if (foot) {
        clear(foot);
        if (actions.length) {
          actions.forEach(({ label, cls, onClick }) => {
            const btn = el('button', cls || 'mini-btn', label);
            btn.type = 'button';
            btn.addEventListener('click', (ev) => { ev.stopPropagation(); onClick(); });
            foot.appendChild(btn);
          });
          foot.classList.remove('hidden');
        } else {
          foot.classList.add('hidden');
        }
      }
    };

    const showSplashHydrationError = (detail) => {
      const fp = $('fault-panel');
      if (fp) fp.classList.add('hidden');
      setBootSeq({
        showBox: true,
        title: 'CONNECTION INTERRUPTED',
        badge: 'OFFLINE',
        badgeCls: 'err',
        bar: { visible: false },
        hold: true,
        steps: [
          ['01', 'Loading memory archive', 'FAILED', 'err', 'Daemon did not respond to initial chronicle/overview snapshot.'],
        ],
        errorDetail: detail || ($('fault-msg') && $('fault-msg').textContent) || 'Unable to reach Kiroku daemon.',
        actions: [
          { label: 'RETRY', cls: 'mini-btn accent', onClick: retryBootFlow },
          {
            label: 'OPEN LOGS',
            cls: 'mini-btn',
            onClick: () => invoke('open_local_path', { target: 'logs' }).catch(() => {}),
          },
        ],
      });
      return 'held';
    };

    const retryBootFlow = async () => {
      setBootSeq({
        showBox: true,
        title: 'RECHECKING INSTALLATION',
        badge: 'CHECKING',
        badgeCls: 'cyan',
        bar: { visible: true, pct: 18, active: true },
        hold: true,
        steps: [
          ['01', 'Probing chronicle store & daemon', 'RUNNING…', 'run'],
        ],
      });
      const res = await runNetworkBootSequence();
      if (res === 'hydrated') finishSplashToApp();
    };
    state._resumeBootAfterOnboarding = retryBootFlow;

    const startSplashAgentWatcherIfNeeded = () => {
      if (!setupOpen() || state.setup.step !== 'autonomous' || bootSplash.previewMode) return;
      stopSplashAgentWatcher();
      const wasAlreadyReady = !bootSplash.inSplashOnboarding
        && Boolean(state.setup.status && state.setup.status.db_exists)
        && Boolean(state.ops && state.ops.daemon_socket_present);
      bootSplash.agentWatchTimer = setInterval(async () => {
        if (!setupOpen() || state.setup.step !== 'autonomous' || bootSplash.previewMode) {
          stopSplashAgentWatcher();
          return;
        }
        const probe = await invoke('boot_preflight').catch(() => null);
        if (!setupOpen() || state.setup.step !== 'autonomous' || bootSplash.previewMode) {
          stopSplashAgentWatcher();
          return;
        }
        state.setup.handoffProbe = probe;
        if (probe && probe.store_exists && probe.daemon_online && probe.daemon_protocol >= 3) {
          if (bootSplash.inSplashOnboarding) {
            stopSplashAgentWatcher();
            closeSetupWizard();
            return;
          }
          if (!wasAlreadyReady) {
            stopSplashAgentWatcher();
            closeSetupWizard();
            refreshAll();
            showToast('Store & daemon ready ✓');
            return;
          }
        }
        renderSetupWizard();
      }, 2000);
    };
    state._startSplashAgentWatcherIfNeeded = startSplashAgentWatcherIfNeeded;

    const enterSplashOnboarding = (step = 'choose', { preview = false } = {}) => {
      bootSplash.holdInteractive = true;
      bootSplash.inSplashOnboarding = true;
      const splashEl = $('boot-splash');
      const bd = $('setup-backdrop');
      const dock = $('boot-preview-dock');
      if (splashEl) splashEl.classList.add('onboarding-active');
      if (bd) bd.classList.add('in-splash');
      if (preview && dock) dock.classList.add('hidden');
      openSetupWizard(step).then(() => {
        ensureAnimLoop();
        if (step === 'autonomous') startSplashAgentWatcherIfNeeded();
      });
    };

    const syncStatusTag = (st, detail) => {
      const d = String(detail || '');
      if (st === 'run') return 'RUNNING…';
      if (st === 'warn') return 'WARNING';
      if (st === 'err') return 'FAILED';
      if (st === 'ok') return /^SKIPPED/i.test(d) ? 'SKIPPED' : 'OK';
      return String(st || 'PENDING').toUpperCase();
    };

    const runUpgradeSyncFlow = async (pf, ignoreEnvOverride = false) => {
      const liveSteps = [
        ['01', 'Drain legacy daemon', 'PENDING', 'dim', ''],
        ['02', 'Verify store & schema migrations', 'PENDING', 'dim', ''],
        ['03', 'Sync CLI binary & AI harnesses', 'PENDING', 'dim', ''],
        ['04', 'Launch Kiroku daemon (proto v3)', 'PENDING', 'dim', ''],
      ];
      const paintSync = (pct, active, badgeTxt, badgeCls) => {
        setBootSeq({
          showBox: true,
          title: 'SYNCHRONIZING INSTALLATION',
          badge: badgeTxt || (active ? 'SYNCING' : 'PROTO v3 · READY'),
          badgeCls: badgeCls || (active ? 'cyan' : 'ok'),
          bar: { visible: true, pct, active, done: !active && pct >= 100 },
          hold: true,
          steps: liveSteps,
        });
      };
      state._onBootProgress = (ev) => {
        const stepNum = Number(ev.step || ev.step_index) || 1;
        const idx = Math.max(0, Math.min(liveSteps.length - 1, stepNum - 1));
        const st = ev.status || 'run';
        const detail = String(ev.detail || '').replace(/^(?:OK|SKIPPED)\s*[—-]\s*/i, '');
        liveSteps[idx] = [
          String(idx + 1).padStart(2, '0'),
          ev.label || liveSteps[idx][1],
          syncStatusTag(st, ev.detail),
          st,
          detail,
        ];
        // Strictly monotonic 10..80% across steps 1..4 (reserving 90% -> 100% for chronicle hydration!)
        const doneCount = liveSteps.filter((r) => r[3] === 'ok' || r[3] === 'warn').length;
        const activeBump = st === 'run' ? 10 : 0;
        const pct = Math.min(80, doneCount * 20 + activeBump);
        paintSync(pct, true, 'SYNCING', 'cyan');
      };
      paintSync(10, true, 'SYNCING', 'cyan');
      const syncRes = await invoke('run_splash_upgrade_sync', { ignoreEnvOverride }).catch((err) => ({
        ok: false,
        steps: [],
        daemon_pid: null,
        daemon_protocol: 0,
        error: errText(err),
      }));
      state._onBootProgress = null;

      if (!syncRes || !syncRes.ok) {
        const after = await invoke('boot_preflight').catch(() => pf);
        const envShadow = Boolean(after && after.env_bin_override && after.sidecar_path && !ignoreEnvOverride);
        const actions = [];
        if (envShadow) {
          actions.push({
            label: 'USE BUNDLED SERVER',
            cls: 'mini-btn accent',
            onClick: async () => {
              const ok = await runUpgradeSyncFlow(after, true);
              if (ok === 'hydrated') finishSplashToApp();
            },
          });
        }
        actions.push({
          label: 'RETRY',
          cls: envShadow ? 'mini-btn' : 'mini-btn accent',
          onClick: retryBootFlow,
        });
        actions.push({
          label: 'OPEN LOGS',
          cls: 'mini-btn',
          onClick: () => invoke('open_local_path', { target: 'logs' }).catch(() => {}),
        });
        setBootSeq({
          showBox: true,
          title: envShadow ? 'KIROKU_BIN OVERRIDE MISMATCH' : 'UPGRADE SYNC BLOCKED',
          badge: 'ACTION REQUIRED',
          badgeCls: envShadow ? 'warn' : 'err',
          bar: { visible: false },
          hold: true,
          steps: envShadow
            ? [
                ['01', 'KIROKU_BIN env override', 'MISMATCH', 'warn', shortenSplashPath(after.env_bin_override)],
                ['02', 'Bundled sidecar binary', 'READY', 'ok', shortenSplashPath(after.sidecar_path)],
              ]
            : liveSteps,
          errorDetail: (syncRes && syncRes.error) || 'Upgrade sync did not complete.',
          actions,
        });
        return 'held';
      }

      paintSync(90, true, 'LOADING', 'cyan');
      await refreshAll();
      if (!state.overview) return showSplashHydrationError();
      paintSync(100, false, 'PROTO v3 · READY', 'ok');
      await new Promise((resolve) => setTimeout(resolve, reduceMotion.matches ? 40 : 240));
      return 'hydrated';
    };

    let locatingStore = false;
    const locateExistingStoreFromSplash = async () => {
      if (locatingStore) return;
      locatingStore = true;
      try {
        const res = await invoke('locate_existing_store', { path: null });
        if (!res || res.cancelled) return;
        if (!res.ok) {
          showToast(res.error || 'Selected folder does not contain a valid Kiroku store.', true);
          return;
        }
        state.setup.status = null;
        state.setup.initDraft = null;
        state.configOriginal = null;
        state.configDraft = null;
        showToast(`Linked store at ${shortenSplashPath(res.data_dir || res.db_path || '')}`);
        await retryBootFlow();
      } catch (err) {
        showToast(errText(err) || 'Could not locate existing store.', true);
      } finally {
        locatingStore = false;
      }
    };

    const runNetworkBootSequence = async (preflightPromise = null) => {
      setBootBar({ visible: true, pct: 22, active: true });
      const pf = await (preflightPromise || invoke('boot_preflight').catch(() => null));
      if (!pf) {
        setBootBar({ visible: true, pct: 58, active: true });
        await refreshAll();
        if (!state.overview) return showSplashHydrationError();
        setBootBar({ visible: true, pct: 100, active: false, done: true });
        return 'hydrated';
      }

      // 1. Corrupt config.toml or dual-DB ambiguity — fail closed immediately with surgical fix action (no fake progress bar)
      if (pf.config_error) {
        const isDualDb = /both non-empty chronicle\.db and kiroku\.db|ambiguous kiroku store/i.test(pf.config_error);
        setBootSeq({
          showBox: true,
          title: isDualDb ? 'DUAL DATABASE CONFLICT' : 'CONFIGURATION ERROR',
          badge: isDualDb ? 'AMBIGUOUS STORE' : 'SYNTAX ERROR',
          badgeCls: 'err',
          bar: { visible: false },
          hold: true,
          steps: [
            isDualDb
              ? ['01', 'Data directory', 'DUAL DB DETECTED', 'err', shortenSplashPath(pf.data_dir_path || '')]
              : ['01', 'Config file', 'INVALID TOML', 'err', shortenSplashPath(pf.config_path || 'config.toml')],
          ],
          errorDetail: pf.config_error,
          actions: [
            {
              label: isDualDb ? 'OPEN DATA FOLDER' : 'OPEN CONFIG',
              cls: 'mini-btn accent',
              onClick: () => invoke('open_local_path', { target: isDualDb ? 'data_dir' : 'config' }).catch(() => {}),
            },
            { label: 'RETRY', cls: 'mini-btn', onClick: retryBootFlow },
          ],
        });
        return 'held';
      }

      // 2. First-start fresh install — keep onboarding INSIDE the 3D splash frame (zero empty main UI!)
      if (pf.needs_onboarding) {
        setBootSeq({
          showBox: true,
          title: 'FIRST-TIME SETUP',
          badge: 'NEW STORE',
          badgeCls: 'cyan',
          bar: { visible: false },
          hold: true,
          steps: [
            ['01', 'Chronicle store', pf.store_exists ? 'FOUND' : 'NOT INITIALIZED', pf.store_exists ? 'ok' : 'warn', shortenSplashPath(pf.data_dir_path)],
            ['02', 'Kiroku server binary', pf.binary_version ? `v${pf.binary_version}` : (pf.binary_path ? 'READY' : 'NOT FOUND'), pf.binary_path ? 'ok' : 'warn', pf.binary_path ? shortenSplashPath(pf.binary_path) : 'Install via Agent Handoff or Guided Setup'],
            ['03', 'Detected AI harnesses', `${pf.detected_harnesses_count} FOUND`, pf.detected_harnesses_count ? 'ok' : 'dim'],
          ],
          actions: [
            {
              label: 'LOCATE EXISTING STORE',
              cls: 'mini-btn',
              onClick: locateExistingStoreFromSplash,
            },
            {
              label: 'BEGIN SETUP →',
              cls: 'inv-btn',
              onClick: () => enterSplashOnboarding('choose'),
            },
          ],
        });
        return 'held';
      }

      // 3. Legacy daemon (proto < 3) OR CLI/harness version skew — full UPGRADING.md 4-step sync
      if (pf.needs_upgrade_sync || (pf.daemon_online && pf.daemon_protocol < 3)) {
        return runUpgradeSyncFlow(pf, false);
      }

      // 4. Cold boot (store exists, daemon offline) — 3 real discrete steps (held until fully hydrated!)
      if (!pf.daemon_online) {
        setBootSeq({
          showBox: true,
          title: 'DAEMON STARTUP',
          badge: 'STARTING',
          badgeCls: 'cyan',
          bar: { visible: true, pct: 33, active: true },
          hold: true,
          steps: [
            ['01', 'Chronicle store', 'READY', 'ok'],
            ['02', 'Launching Kiroku daemon', 'STARTING…', 'run'],
            ['03', 'Loading memory archive', 'PENDING', 'dim'],
          ],
        });
        const startRes = await invoke('daemon_control', { action: 'start' }).catch((err) => ({ ok: false, detail: errText(err) }));
        const after = await invoke('boot_preflight').catch(() => pf);
        if (!after.daemon_online || after.daemon_protocol < 3) {
          const envShadow = Boolean(after.env_bin_override && after.sidecar_path);
          const actions = [];
          if (envShadow) {
            actions.push({
              label: 'USE BUNDLED SERVER',
              cls: 'mini-btn accent',
              onClick: async () => {
                const ok = await runUpgradeSyncFlow(after, true);
                if (ok === 'hydrated') finishSplashToApp();
              },
            });
          }
          actions.push({ label: 'RETRY', cls: envShadow ? 'mini-btn' : 'mini-btn accent', onClick: retryBootFlow });
          actions.push({
            label: 'OPEN LOGS',
            cls: 'mini-btn',
            onClick: () => invoke('open_local_path', { target: 'logs' }).catch(() => {}),
          });
          setBootSeq({
            showBox: true,
            title: 'DAEMON STARTUP FAILED',
            badge: 'OFFLINE',
            badgeCls: 'err',
            bar: { visible: false },
            hold: true,
            steps: [
              ['01', 'Daemon socket', 'UNREACHABLE', 'err'],
              ['02', 'Server binary', after.binary_path ? (after.binary_version ? `v${after.binary_version}` : 'FOUND') : 'NOT FOUND', after.binary_path ? 'ok' : 'err', after.binary_path ? shortenSplashPath(after.binary_path) : ''],
            ],
            errorDetail: (startRes && startRes.detail) || 'Daemon failed to become ready.',
            actions,
          });
          return 'held';
        }
        setBootSeq({
          showBox: true,
          title: 'DAEMON STARTUP',
          badge: `PROTO v${after.daemon_protocol}`,
          badgeCls: 'cyan',
          bar: { visible: true, pct: 68, active: true },
          hold: true,
          steps: [
            ['01', 'Chronicle store', 'READY', 'ok'],
            ['02', 'Kiroku daemon online', after.daemon_pid ? `PID ${after.daemon_pid}` : 'ONLINE', 'ok'],
            ['03', 'Loading memory archive', 'LOADING…', 'run'],
          ],
        });
        await refreshAll();
        if (!state.overview) return showSplashHydrationError();
        setBootSeq({
          showBox: true,
          title: 'DAEMON STARTUP',
          badge: `PROTO v${after.daemon_protocol} · READY`,
          badgeCls: 'ok',
          bar: { visible: true, pct: 100, active: false, done: true },
          hold: true,
          steps: [
            ['01', 'Chronicle store', 'READY', 'ok'],
            ['02', 'Kiroku daemon online', after.daemon_pid ? `PID ${after.daemon_pid}` : 'ONLINE', 'ok'],
            ['03', 'Loading memory archive', 'READY', 'ok'],
          ],
        });
        await new Promise((resolve) => setTimeout(resolve, reduceMotion.matches ? 40 : 240));
        return 'hydrated';
      }

      // 5. Warm fast boot (daemon online @ proto v3, no sync needed) — zero box flash, smooth real 2-step bar!
      setBootSeq({
        showBox: false,
        bar: { visible: true, pct: 54, active: true },
        hold: false,
      });
      await refreshAll();
      if (!state.overview) return showSplashHydrationError();
      setBootBar({ visible: true, pct: 100, active: false, done: true });
      return 'hydrated';
    };

    // Dev-only interactive Splash State Preview (inspect all 8 permutations without mutating daemon/DB)
    state._openSplashPreview = () => {
      const elSplash = $('boot-splash');
      const dock = $('boot-preview-dock');
      if (!elSplash || !dock) return;
      clearTimeout(bootSplash.finishTimer);
      clearSplashPreviewTimers();
      bootSplash.active = true;
      bootSplash.exiting = false;
      bootSplash.previewMode = true;
      bootSplash.holdInteractive = true;
      bootSplash.startedAt = performance.now();
      bootSplash.drawnStatic = false;
      ensureAnimLoop();
      elSplash.classList.remove('hidden', 'exiting', 'onboarding-active', 'revealed');
      void elSplash.offsetWidth;
      elSplash.classList.add('revealed', 'holding');

      const previewStates = [
        {
          id: 'warm',
          label: 'WARM',
          run: () => {
            setBootSeq({ showBox: false, bar: { visible: true, pct: 54, active: true }, hold: true });
            bootSplash.previewTimers.push(setTimeout(() => setBootBar({ visible: true, pct: 100, active: false, done: true }), 720));
          },
        },
        {
          id: 'cold',
          label: 'COLD',
          run: () => {
            setBootSeq({
              showBox: true, title: 'DAEMON STARTUP', badge: 'STARTING', badgeCls: 'cyan',
              bar: { visible: true, pct: 33, active: true }, hold: true,
              steps: [
                ['01', 'Chronicle store', 'READY', 'ok'],
                ['02', 'Launching Kiroku daemon', 'STARTING…', 'run'],
                ['03', 'Loading memory archive', 'PENDING', 'dim'],
              ],
            });
            bootSplash.previewTimers.push(
              setTimeout(() => setBootSeq({
                showBox: true, title: 'DAEMON STARTUP', badge: 'PROTO v3', badgeCls: 'cyan',
                bar: { visible: true, pct: 68, active: true }, hold: true,
                steps: [
                  ['01', 'Chronicle store', 'READY', 'ok'],
                  ['02', 'Kiroku daemon online', 'PID 70093', 'ok'],
                  ['03', 'Loading memory archive', 'LOADING…', 'run'],
                ],
              }), 650),
              setTimeout(() => setBootSeq({
                showBox: true, title: 'DAEMON STARTUP', badge: 'PROTO v3 · READY', badgeCls: 'ok',
                bar: { visible: true, pct: 100, active: false, done: true }, hold: true,
                steps: [
                  ['01', 'Chronicle store', 'READY', 'ok'],
                  ['02', 'Kiroku daemon online', 'PID 70093', 'ok'],
                  ['03', 'Loading memory archive', 'READY', 'ok'],
                ],
              }), 1350)
            );
          },
        },
        {
          id: 'cold-fail',
          label: 'COLD FAIL',
          run: () => setBootSeq({
            showBox: true, title: 'DAEMON STARTUP FAILED', badge: 'OFFLINE', badgeCls: 'err',
            bar: { visible: false }, hold: true,
            steps: [
              ['01', 'Daemon socket', 'UNREACHABLE', 'err'],
              ['02', 'Server binary', 'v1.5.0', 'ok', '~/Kiroku/bin/kiroku'],
            ],
            errorDetail: 'Daemon exited with status 1: address already in use (chronicle.sock).',
            actions: [
              { label: 'RETRY', cls: 'mini-btn accent', onClick: () => showToast('Preview: RETRY') },
              { label: 'OPEN LOGS', cls: 'mini-btn', onClick: () => showToast('Preview: OPEN LOGS') },
            ],
          }),
        },
        {
          id: 'sync',
          label: 'SYNC 1–4',
          run: () => {
            const frames = [
              [10, 'SYNCING', 'cyan', [
                ['01', 'Drain legacy daemon', 'RUNNING…', 'run', 'Stopping running daemon (proto v2)…'],
                ['02', 'Verify store & schema migrations', 'PENDING', 'dim'],
                ['03', 'Sync CLI binary & AI harnesses', 'PENDING', 'dim'],
                ['04', 'Launch Kiroku daemon (proto v3)', 'PENDING', 'dim'],
              ]],
              [30, 'SYNCING', 'cyan', [
                ['01', 'Drain legacy daemon', 'OK', 'ok', 'Stopped daemon PID 11517 (proto v2).'],
                ['02', 'Verify store & schema migrations', 'RUNNING…', 'run', 'Running kiroku verify…'],
                ['03', 'Sync CLI binary & AI harnesses', 'PENDING', 'dim'],
                ['04', 'Launch Kiroku daemon (proto v3)', 'PENDING', 'dim'],
              ]],
              [50, 'SYNCING', 'cyan', [
                ['01', 'Drain legacy daemon', 'OK', 'ok', 'Stopped daemon PID 11517 (proto v2).'],
                ['02', 'Verify store & schema migrations', 'OK', 'ok', 'Store verified and schema migrations up to date.'],
                ['03', 'Sync CLI binary & AI harnesses', 'RUNNING…', 'run', 'Syncing standalone CLI & AI harnesses…'],
                ['04', 'Launch Kiroku daemon (proto v3)', 'PENDING', 'dim'],
              ]],
              [70, 'SYNCING', 'cyan', [
                ['01', 'Drain legacy daemon', 'OK', 'ok', 'Stopped daemon PID 11517 (proto v2).'],
                ['02', 'Verify store & schema migrations', 'OK', 'ok', 'Store verified and schema migrations up to date.'],
                ['03', 'Sync CLI binary & AI harnesses', 'OK', 'ok', 'Updated ~/Kiroku/bin/kiroku · 4 harnesses synced.'],
                ['04', 'Launch Kiroku daemon (proto v3)', 'RUNNING…', 'run', 'Launching Kiroku daemon…'],
              ]],
              [100, 'PROTO v3 · READY', 'ok', [
                ['01', 'Drain legacy daemon', 'OK', 'ok', 'Stopped daemon PID 11517 (proto v2).'],
                ['02', 'Verify store & schema migrations', 'OK', 'ok', 'Store verified and schema migrations up to date.'],
                ['03', 'Sync CLI binary & AI harnesses', 'OK', 'ok', 'Updated ~/Kiroku/bin/kiroku · 4 harnesses synced.'],
                ['04', 'Launch Kiroku daemon (proto v3)', 'OK', 'ok', 'Daemon online PID 70093 (proto v3).'],
              ]],
            ];
            frames.forEach(([pct, badge, cls, steps], i) => {
              bootSplash.previewTimers.push(setTimeout(() => {
                setBootSeq({
                  showBox: true, title: 'SYNCHRONIZING INSTALLATION', badge, badgeCls: cls,
                  bar: { visible: true, pct, active: pct < 100, done: pct >= 100 }, hold: true, steps,
                });
              }, i * 580));
            });
          },
        },
        {
          id: 'shadow',
          label: 'BIN SHADOW',
          run: () => setBootSeq({
            showBox: true, title: 'KIROKU_BIN OVERRIDE MISMATCH', badge: 'ACTION REQUIRED', badgeCls: 'warn',
            bar: { visible: false }, hold: true,
            steps: [
              ['01', 'KIROKU_BIN env override', 'MISMATCH', 'warn', '~/.local/bin/kiroku (v1.4.12 · proto v2)'],
              ['02', 'Bundled sidecar binary', 'READY', 'ok', 'Kiroku Chronicle.app/Contents/MacOS/kiroku'],
            ],
            errorDetail: 'Running daemon reports protocol v2 (requires v3). Switch to the bundled sidecar binary or update KIROKU_BIN.',
            actions: [
              { label: 'USE BUNDLED SERVER', cls: 'mini-btn accent', onClick: () => showToast('Preview: USE BUNDLED SERVER') },
              { label: 'RETRY', cls: 'mini-btn', onClick: () => showToast('Preview: RETRY') },
              { label: 'OPEN LOGS', cls: 'mini-btn', onClick: () => showToast('Preview: OPEN LOGS') },
            ],
          }),
        },
        {
          id: 'fresh',
          label: 'FRESH',
          run: () => setBootSeq({
            showBox: true, title: 'FIRST-TIME SETUP', badge: 'NEW STORE', badgeCls: 'cyan',
            bar: { visible: false }, hold: true,
            steps: [
              ['01', 'Chronicle store', 'NOT INITIALIZED', 'warn', '~/Kiroku/data'],
              ['02', 'Kiroku server binary', 'v1.5.0', 'ok', '~/Kiroku/bin/kiroku'],
              ['03', 'Detected AI harnesses', '5 FOUND', 'ok'],
            ],
            actions: [
              { label: 'LOCATE EXISTING STORE', cls: 'mini-btn', onClick: () => showToast('Preview: LOCATE EXISTING STORE') },
              { label: 'BEGIN SETUP →', cls: 'inv-btn', onClick: () => enterSplashOnboarding('choose', { preview: true }) },
            ],
          }),
        },
        {
          id: 'cfg-err',
          label: 'BAD CONFIG',
          run: () => setBootSeq({
            showBox: true, title: 'CONFIGURATION ERROR', badge: 'SYNTAX ERROR', badgeCls: 'err',
            bar: { visible: false }, hold: true,
            steps: [
              ['01', 'Config file', 'INVALID TOML', 'err', '~/Kiroku/data/config.toml'],
            ],
            errorDetail: 'config.toml parse error: expected `=` after key at line 42 column 12',
            actions: [
              { label: 'OPEN CONFIG', cls: 'mini-btn accent', onClick: () => showToast('Preview: OPEN CONFIG') },
              { label: 'RETRY', cls: 'mini-btn', onClick: () => showToast('Preview: RETRY') },
            ],
          }),
        },
        {
          id: 'hydrate-err',
          label: 'HYDRATE ERR',
          run: () => showSplashHydrationError('RPC timeout waiting for chronicle/overview on chronicle.sock'),
        },
      ];

      let activeId = 'warm';
      const paintDock = () => {
        clear(dock);
        dock.appendChild(el('span', 'boot-preview-lbl', 'SPLASH PREVIEW'));
        previewStates.forEach((ps) => {
          const b = el('button', 'mini-btn' + (ps.id === activeId ? ' active' : ''), ps.label);
          b.type = 'button';
          b.addEventListener('click', (ev) => {
            ev.stopPropagation();
            clearSplashPreviewTimers();
            activeId = ps.id;
            paintDock();
            ps.run();
          });
          dock.appendChild(b);
        });
        const exitBtn = el('button', 'mini-btn danger', '✕ EXIT');
        exitBtn.type = 'button';
        exitBtn.addEventListener('click', (ev) => { ev.stopPropagation(); dismissBootSplash(true); });
        dock.appendChild(exitBtn);
      };
      dock.classList.remove('hidden');
      paintDock();
      previewStates[0].run();
    };

    const finishSplashToApp = () => {
      state.bootElapsedMs = Math.round(performance.now() - state.t0);
      bootSplash.dataReady = true;
      bootSplash.holdInteractive = false;
      dismissBootSplash(false);
      preloadBackgroundPanels();
      setTimeout(() => maybeAutoVerifyChain(), 350);
      setTimeout(async () => {
        try {
          const post = await invoke('check_post_update_state');
          state.postUpdateState = post;
          syncSystemBadge();
          if (post && post.needs_reconcile && !hasBlockingModal()) {
            closeActiveDropdown();
            closeCmdk();
            closeSpotlight();
            $('tray-popover').classList.add('hidden');
            $('post-update-backdrop').classList.remove('hidden');
            renderPostUpdateModal();
            runPostUpdateReconcile();
          }
        } catch (_) { /* ignore */ }
        checkAppUpdateBackground();
      }, 1500);
    };

    // Kick off fast read-only preflight off the main thread while preparing Frame 1,
    // without touching the progress bar until the window is actually visible!
    const preflightPromise = invoke('boot_preflight').catch(() => null);

    // Ensure embedded WOFF2 fonts + initial 3D frame are painted before revealing the window
    // (capped tightly so hidden-window rAF throttling on macOS/Windows/Wayland can never stall launch).
    const fontsReady = document.fonts && document.fonts.ready ? document.fonts.ready : Promise.resolve();
    await Promise.race([fontsReady, new Promise((resolve) => setTimeout(resolve, 120))]);

    drawBootSplash3D(performance.now());
    ensureAnimLoop();

    await Promise.race([
      new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
      new Promise((resolve) => setTimeout(resolve, 90)),
    ]);
    try { await invoke('show_main_window'); } catch (_) { /* browser / headless harness */ }
    bootSplash.startedAt = performance.now();
    const splashRevealEl = $('boot-splash');
    if (splashRevealEl) splashRevealEl.classList.add('revealed');
    drawBootSplash3D(bootSplash.startedAt);
    const bootOutcome = runNetworkBootSequence(preflightPromise);

    // Silently warm secondary views (Chapters, Core/Facts, Hubs, Embedder Catalog, Setup & Backfill)
    // off the main thread after boot so every tab & wizard step opens instantaneously with zero pop-in.
    function preloadBackgroundPanels() {
      const quiet = (p) => p.catch(() => null);
      setTimeout(async () => {
        if (!state.overview) return;
        const [chs, core, facts, hubs] = await Promise.all([
          !state.chapters.length ? quiet(invoke('list_chapters', { author: state.selectedAuthor, limit: CHAPTER_LIMIT, offset: 0 })) : null,
          !state.coreSections.length ? quiet(invoke('list_core_sections')) : null,
          !state.facts.length ? quiet(invoke('list_facts', { includeRetired: state.includeRetiredFacts, latestOnly: true, limit: FACT_LIMIT, offset: 0 })) : null,
          !state.hubs.length ? quiet(invoke('get_top_hubs', { limit: state.hubsLimit })) : null,
        ]);
        if (chs && !state.chapters.length) {
          state.chapters = chs.map((c) => ({ ...c, isChapter: true }));
          state.feedHasMore.chapters = chs.length >= CHAPTER_LIMIT;
          if (state.feedMode === 'chapters') renderFeed();
        }
        if (core && !state.coreSections.length) {
          state.coreSections = core;
          const scopes = coreScopes();
          if (!scopes.includes(state.selectedScope)) {
            const preferred = state.configOriginal && state.configOriginal.default_agent_id;
            state.selectedScope = scopes.includes(preferred) ? preferred : scopes[0] || null;
          }
          if (state.view === 'memory') { renderCoreTabs(); renderCoreSections(); }
        }
        if (facts && !state.facts.length) {
          state.facts = facts;
          state.factsHasMore = facts.length >= FACT_LIMIT;
          if (state.view === 'memory') renderFacts();
        }
        if (hubs && !state.hubs.length) {
          state.hubs = hubs;
          state.hubsHasMore = hubs.length >= state.hubsLimit && state.hubsLimit < HUBS_MAX_LIMIT;
          if (state.view === 'graph') renderHubList();
        }

        // Stage 2: hardware embedder catalog + setup status (backfill discovery runs lazily on Setup Step 3!)
        const [cat, st] = await Promise.all([
          !state.embedderCatalog && !state.embedderLoading ? quiet(invoke('get_embedder_catalog')) : null,
          !state.setup.status ? quiet(invoke('get_setup_status')) : null,
        ]);
        if (cat && !state.embedderCatalog) {
          state.embedderCatalog = cat;
          if (state.view === 'settings' && state.settingsSection === 'watcher') renderSettingsPanel();
        }
        if (st && !state.setup.status) {
          state.setup.status = st;
        }
      }, 450);
    }

    try {
      const outcome = await bootOutcome;
      if (outcome === 'hydrated') finishSplashToApp();
    } catch (_) {
      finishSplashToApp();
    }
  })();
})();
