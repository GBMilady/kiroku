import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { Plugin } from "@opencode/plugin";

const PLUGIN_DIR = dirname(fileURLToPath(import.meta.url));
const MAX_CACHED_SESSIONS = 256;
const HOOK_TIMEOUT_MS = 4000;
const INJECTED_SENTINEL = "<!-- kiroku:opencode:injected -->";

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

function resolveKirokuBin(opts, fileCfg) {
  const explicit =
    opts?.kirokuBin ||
    opts?.kiroku_bin ||
    process.env.KIROKU_BIN ||
    fileCfg.kiroku_bin;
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

function resolveDataDir(opts, fileCfg) {
  const explicit =
    opts?.dataDir ||
    opts?.data_dir ||
    process.env.KIROKU_DATA_DIR ||
    fileCfg.data_dir;
  if (typeof explicit === "string" && explicit.trim()) {
    return explicit.trim();
  }
  const homeData = join(homedir(), "Kiroku", "data");
  if (existsSync(join(homeData, "chronicle.db"))) {
    return homeData;
  }
  return null;
}

function resolveBudget(opts, fileCfg) {
  const raw = opts?.budget ?? opts?.brief_budget ?? fileCfg.brief_budget;
  if (typeof raw === "number" && Number.isFinite(raw) && raw >= 2048) {
    return String(Math.floor(raw));
  }
  return null;
}

function modelKeyOf(model) {
  if (!model) return "";
  if (typeof model === "string") return model.trim();
  if (typeof model === "object") {
    const prov = typeof model.providerID === "string" ? model.providerID.trim() : "";
    const id = typeof model.id === "string" ? model.id.trim() : "";
    if (prov && id) return `${prov}/${id}`;
    return id || prov;
  }
  return "";
}

function alreadyInjected(systemArr) {
  if (!Array.isArray(systemArr)) return false;
  return systemArr.some((block) => {
    const txt = typeof block === "string" ? block : block?.text;
    return typeof txt === "string" && txt.includes(INJECTED_SENTINEL);
  });
}

function fetchKirokuHookPayload({ kirokuBin, dataDir, budget, phase, model, cwd }) {
  const args = [];
  if (dataDir) {
    args.push("--data-dir", dataDir);
  }
  args.push("hook", phase, "--harness", "opencode", "--format", "text");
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

export default Plugin.define({
  id: "kiroku",
  async setup(ctx) {
    const opts = ctx?.options ?? {};
    const fileCfg = readLocalConfig();
    if (
      opts.enabled === false ||
      fileCfg.enabled === false ||
      process.env.KIROKU_OPENCODE_PLUGIN_DISABLE === "1"
    ) {
      return;
    }

    const kirokuBin = resolveKirokuBin(opts, fileCfg);
    const dataDir = resolveDataDir(opts, fileCfg);
    const budget = resolveBudget(opts, fileCfg);

    // Per-session cache keeps the injected system block byte-identical across turns
    // so downstream prompt caches (e.g. Inference.net / Anthropic / llama.cpp) stay hot.
    const sessionCache = new Map();
    const postCompactSessions = new Set();

    const setCached = (sid, entry) => {
      if (sessionCache.size >= MAX_CACHED_SESSIONS && !sessionCache.has(sid)) {
        const oldestKey = sessionCache.keys().next().value;
        if (oldestKey !== undefined) sessionCache.delete(oldestKey);
      }
      sessionCache.set(sid, entry);
    };

    await ctx.session.hook("compaction", async (event) => {
      try {
        const sid = event?.sessionID;
        if (sid) {
          sessionCache.delete(sid);
          postCompactSessions.add(sid);
        }
      } catch {
        // fail-open
      }
    });

    await ctx.session.hook("context", async (event) => {
      try {
        if (!event || !Array.isArray(event.system)) return;
        // Skip Kiroku's own unattended sleep consolidation runs.
        if (
          process.env.KIROKU_SLEEP_ORIGIN ||
          event.agent === "kiroku-sleep"
        ) {
          return;
        }
        if (alreadyInjected(event.system)) return;

        const sid = event.sessionID || "__ephemeral__";
        const mKey = modelKeyOf(event.model);
        const cached = sessionCache.get(sid);

        let payload = null;
        if (cached && cached.modelKey === mKey && !postCompactSessions.has(sid)) {
          payload = cached.payload;
        } else {
          const phase = postCompactSessions.has(sid)
            ? "post-compact"
            : "session-start";
          const cwd =
            event.cwd ||
            ctx?.worktree?.directory ||
            process.cwd();
          payload = fetchKirokuHookPayload({
            kirokuBin,
            dataDir,
            budget,
            phase,
            model: event.model,
            cwd,
          });
          postCompactSessions.delete(sid);
          if (payload) {
            setCached(sid, { modelKey: mKey, payload });
          }
        }

        if (payload) {
          event.system.push({
            type: "text",
            text: `${INJECTED_SENTINEL}\n${payload}`,
          });
        }
      } catch {
        // Always fail-open so OpenCode never breaks if Kiroku is unavailable.
      }
    });
  },
});
