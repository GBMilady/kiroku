import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const PLUGIN_DIR = dirname(fileURLToPath(import.meta.url));
const MAX_CACHED_SESSIONS = 256;
const HOOK_TIMEOUT_MS = 4000;
const INJECTED_SENTINEL = "<!-- kiroku:pi:injected -->";

function readLocalConfig() {
  try {
    const cfgPath = join(PLUGIN_DIR, "config.json");
    if (!existsSync(cfgPath)) return {};
    const parsed = JSON.parse(readFileSync(cfgPath, "utf8"));
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

function resolveKirokuBin(fileCfg) {
  const explicit = process.env.KIROKU_BIN || fileCfg.kiroku_bin;
  if (typeof explicit === "string" && explicit.trim()) {
    return explicit.trim();
  }
  const home = homedir();
  for (const candidate of [
    join(home, "Kiroku", "bin", "kiroku"),
    join(home, ".local", "bin", "kiroku"),
    "/opt/homebrew/bin/kiroku",
    "/usr/local/bin/kiroku",
  ]) {
    if (existsSync(candidate)) return candidate;
  }
  return "kiroku";
}

function resolveDataDir(fileCfg) {
  const explicit = process.env.KIROKU_DATA_DIR || fileCfg.data_dir;
  if (typeof explicit === "string" && explicit.trim()) {
    return explicit.trim();
  }
  const homeData = join(homedir(), "Kiroku", "data");
  if (existsSync(join(homeData, "chronicle.db"))) {
    return homeData;
  }
  return null;
}

function resolveBudget(fileCfg) {
  const raw = fileCfg.brief_budget;
  if (typeof raw === "number" && Number.isFinite(raw) && raw >= 2048) {
    return String(Math.floor(raw));
  }
  return null;
}

function resolveHarness(fileCfg) {
  if (typeof fileCfg.harness === "string" && fileCfg.harness.trim()) {
    return fileCfg.harness.trim().toLowerCase();
  }
  if (PLUGIN_DIR.includes("/.omp/") || PLUGIN_DIR.includes("\\.omp\\")) {
    return "omp";
  }
  return "pi";
}

function extractModelObject(event, ctx) {
  const m = ctx?.model ?? event?.systemPromptOptions?.model ?? null;
  if (!m) return null;
  if (typeof m === "string") return m.trim() || null;
  if (typeof m === "object") {
    const provider =
      typeof m.provider === "string"
        ? m.provider.trim()
        : typeof m.providerID === "string"
          ? m.providerID.trim()
          : "";
    const id = typeof m.id === "string" ? m.id.trim() : "";
    if (provider && id) {
      return { providerID: provider, id };
    }
    return id || provider || null;
  }
  return null;
}

function modelKeyOf(model) {
  if (!model) return "";
  if (typeof model === "string") return model;
  if (typeof model === "object") {
    const p = typeof model.providerID === "string" ? model.providerID : "";
    const id = typeof model.id === "string" ? model.id : "";
    if (p && id) return `${p}/${id}`;
    return id || p;
  }
  return "";
}

function getSessionId(ctx) {
  try {
    const sm = ctx?.sessionManager;
    if (sm && typeof sm.getSessionId === "function") {
      const id = sm.getSessionId();
      if (typeof id === "string" && id.trim()) return id.trim();
    }
    if (typeof sm?.sessionId === "string" && sm.sessionId.trim()) {
      return sm.sessionId.trim();
    }
  } catch {
    // ignore
  }
  return "__ephemeral__";
}

function fetchKirokuHookPayload({
  kirokuBin,
  dataDir,
  budget,
  harness,
  phase,
  model,
  cwd,
}) {
  const args = [];
  if (dataDir) {
    args.push("--data-dir", dataDir);
  }
  args.push("hook", phase, "--harness", harness, "--format", "text");
  if (budget) {
    args.push("--budget", budget);
  }
  const stdinPayload = JSON.stringify({
    model: model ?? null,
    cwd: cwd ?? null,
  });
  const out = execFileSync(kirokuBin, args, {
    input: stdinPayload,
    encoding: "utf8",
    timeout: HOOK_TIMEOUT_MS,
    stdio: ["pipe", "pipe", "ignore"],
  });
  const trimmed = (out || "").trim();
  return trimmed.length > 0 ? trimmed : null;
}

export default function kirokuExtension(pi) {
  const fileCfg = readLocalConfig();
  if (
    fileCfg.enabled === false ||
    process.env.KIROKU_PI_PLUGIN_DISABLE === "1"
  ) {
    return;
  }

  const kirokuBin = resolveKirokuBin(fileCfg);
  const dataDir = resolveDataDir(fileCfg);
  const budget = resolveBudget(fileCfg);
  const harness = resolveHarness(fileCfg);

  // Per-session cache keeps the injected memory block byte-identical across turns
  // so downstream prompt KV caches stay hot.
  const sessionCache = new Map();
  const postCompactSessions = new Set();

  const setCached = (sid, entry) => {
    if (sessionCache.size >= MAX_CACHED_SESSIONS && !sessionCache.has(sid)) {
      const oldestKey = sessionCache.keys().next().value;
      if (oldestKey !== undefined) sessionCache.delete(oldestKey);
    }
    sessionCache.set(sid, entry);
  };

  pi.on("session_start", (_event, ctx) => {
    try {
      const sid = getSessionId(ctx);
      sessionCache.delete(sid);
      postCompactSessions.delete(sid);
    } catch {
      // fail-open
    }
  });

  pi.on("session_switch", (_event, ctx) => {
    try {
      const sid = getSessionId(ctx);
      sessionCache.delete(sid);
      postCompactSessions.delete(sid);
    } catch {
      // fail-open
    }
  });

  pi.on("session_compact", (_event, ctx) => {
    try {
      const sid = getSessionId(ctx);
      sessionCache.delete(sid);
      postCompactSessions.add(sid);
    } catch {
      // fail-open
    }
  });

  pi.on("before_agent_start", (event, ctx) => {
    try {
      if (!event) return;
      // Skip Kiroku's own unattended sleep runs and OMP parked-subagent revives.
      if (process.env.KIROKU_SLEEP_ORIGIN || event.reason === "revive") {
        return;
      }

      const sid = getSessionId(ctx);
      const model = extractModelObject(event, ctx);
      const mKey = modelKeyOf(model);
      const cached = sessionCache.get(sid);

      let payload = null;
      if (cached && cached.modelKey === mKey && !postCompactSessions.has(sid)) {
        payload = cached.payload;
      } else {
        const phase = postCompactSessions.has(sid)
          ? "post-compact"
          : "session-start";
        const cwd =
          ctx?.cwd || event?.systemPromptOptions?.cwd || process.cwd();
        payload = fetchKirokuHookPayload({
          kirokuBin,
          dataDir,
          budget,
          harness,
          phase,
          model,
          cwd,
        });
        postCompactSessions.delete(sid);
        if (payload) {
          setCached(sid, { modelKey: mKey, payload });
        }
      }

      if (!payload) return;
      const block = `${INJECTED_SENTINEL}\n${payload}`;

      // 1. Upstream Pi v1.12+: mutate structured `systemPromptOptions.sections.kiroku`
      //    so Pi preserves structured SystemMessage section diffing & KV prefix caching.
      if (
        event.systemPromptOptions &&
        event.systemPromptOptions.sections &&
        typeof event.systemPromptOptions.sections === "object"
      ) {
        const existing = event.systemPromptOptions.sections.kiroku;
        if (typeof existing === "string" && existing.includes(INJECTED_SENTINEL)) {
          return;
        }
        event.systemPromptOptions.sections.kiroku = block;
        return;
      }

      // 2. Oh-My-Pi (OMP v19+): `event.systemPrompt` is `string[]`.
      if (Array.isArray(event.systemPrompt)) {
        if (
          event.systemPrompt.some(
            (part) => typeof part === "string" && part.includes(INJECTED_SENTINEL),
          )
        ) {
          return;
        }
        return {
          systemPrompt: [...event.systemPrompt, block],
        };
      }

      // 3. Fallback for hosts exposing a plain string `event.systemPrompt`.
      if (typeof event.systemPrompt === "string") {
        if (event.systemPrompt.includes(INJECTED_SENTINEL)) {
          return;
        }
        return {
          systemPrompt: event.systemPrompt
            ? `${event.systemPrompt}\n\n${block}`
            : block,
        };
      }
    } catch {
      // Always fail-open so Pi / OMP never breaks if Kiroku is unavailable.
    }
  });
}
