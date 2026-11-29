import * as AMLL from "@applemusic-like-lyrics/core";
import "@applemusic-like-lyrics/core/style.css";

declare global {
  interface Window {
    chrome?: {
      webview?: {
        postMessage(msg: unknown): void;
        addEventListener(type: "message", fn: (e: { data: any }) => void): void;
      };
    };
  }
}

interface AmllWord {
  startTime: number;
  endTime: number;
  word: string;
  romanWord: string;
  obscene: boolean;
}

interface AmllLine {
  words: AmllWord[];
  translatedLyric: string;
  romanLyric: string;
  startTime: number;
  endTime: number;
  isBG: boolean;
  isDuet: boolean;
}

interface UiConfig {
  desktopEnabled: boolean;
  desktopLocked: boolean;
  desktopLayout: string;
  desktopLayoutMode: string;
  desktopBackdrop: boolean;
  desktopBackdropMode: string;
  desktopBackdropLabel: string;
  desktopFontSize: number;
  secondaryMode: string;
  secondaryLabel: string;
  accentPreset: string;
  accentLabel: string;
  accentHex: string;
  enableKaraoke: boolean;
  preferKaraoke: boolean;
  exportWordTags: boolean;
  perfMode: "Eco" | "Balanced" | "Ultra";
  perfLabel: string;
  autoT2s: boolean;
  smtcEnabled: boolean;
  smtcOnly: boolean;
  pluginEnabled: boolean;
  standaloneTopmost: boolean;
  showControlBar: boolean;
  autoSaveLrc: boolean;
  panelFontSize: number;
  amllBlur: boolean;
  amllSpring: boolean;
  amllScale: boolean;
  amllDynamicBg: boolean;
}

interface SnapshotMsg {
  type: "snapshot";
  title: string;
  artist: string;
  album: string;
  spec: string;
  hasCover: boolean;
  coverVersion: number;
  durationMs: number;
  posMs: number;
  state: number;
  docVersion: number;
  isSynced: boolean;
  isInstrumental: boolean;
  isLoading: boolean;
  sourceBadge: string;
  statusHint: string;
  offsetMs: number;
  fileOffsetMs: number;
  lines: AmllLine[];
  cfg: UiConfig;
}

interface SearchCandidate {
  id: string;
  source: string;
  sourceKey: string;
  title: string;
  artist: string;
  album: string;
  durationMs: number;
  hasTranslation: boolean;
  hasRomanization: boolean;
  hasKaraoke: boolean;
  preview: string;
}

function post(payload: Record<string, unknown>) {
  window.chrome?.webview?.postMessage(payload);
}

function fmtMMSS(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const m = Math.floor(s / 60);
  const r = s % 60;
  return `${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
}

function makeFallbackCoverUrl(): string {
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 64;
  const ctx = c.getContext("2d");
  if (ctx) {
    const g = ctx.createLinearGradient(0, 0, 64, 64);
    g.addColorStop(0, "#1d3557");
    g.addColorStop(0.5, "#112238");
    g.addColorStop(1, "#2a1b3d");
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, 64, 64);
  }
  return c.toDataURL("image/png");
}

const fallbackCoverUrl = makeFallbackCoverUrl();
const isStandalone = new URLSearchParams(window.location.search).get("standalone") === "1";
document.body.classList.toggle("is-standalone", isStandalone);
const bgHost = document.getElementById("bg-layer")!;
const lyricHost = document.getElementById("lyric-layer")!;

let background: any = null;
let isPlaying = false;
let isVisible = true;
let isIntersecting = true;
let dynamicBgOn = true;
let exportWordTags = true;
let perfMode: "Eco" | "Balanced" | "Ultra" = "Eco";
let anchorPosMs = 0;
let anchorPerfMs = performance.now();
let durationMs = 0;
let userOffsetMs = 0;
let fileOffsetMs = 0;
let lastFrameMs = performance.now();
let lastUpdatePaintMs = 0;
let rafId = 0;
let lastDocKey = "";
let lastCoverKey = "";
let lastTrackTitle = "";
let lastTrackArtist = "";
let lastAppliedBgUrl = "";

document.body.classList.add("perf-eco");
bgHost.style.display = "none";

function ensureBackground(): any {
  if (!dynamicBgOn || perfMode === "Eco") return null;
  if (!background) {
    try {
      const BgRender = (AMLL as any).BackgroundRender;
      const BgCtor = (AMLL as any).MeshGradientRenderer || (AMLL as any).PixiRenderer;
      if (BgRender && BgCtor) {
        background = BgRender.new(BgCtor);
        background.setFPS?.(perfMode === "Ultra" ? 30 : 24);
        background.setRenderScale?.(perfMode === "Ultra" ? 0.55 : 0.45);
        background.setFlowSpeed?.(perfMode === "Ultra" ? 1.4 : 1.15);
        bgHost.appendChild(background.getElement());
        background.setAlbum?.(lastAppliedBgUrl || fallbackCoverUrl, false);
      }
    } catch {
      background = null;
    }
  }
  return background;
}

const LyricPlayerCtor = (AMLL as any).DomLyricPlayer || (AMLL as any).LyricPlayer;
const player: any = new LyricPlayerCtor();
player.setAlignAnchor?.("center");
player.setAlignPosition?.(0.36);
player.setEnableSpring?.(true);
player.setEnableBlur?.(false);
player.setEnableScale?.(false);
player.setEnableAutoSeekDetection?.(false);
player.setWordFadeWidth?.(0.5);
lyricHost.appendChild(player.getElement());

function rawNowMs(): number {
  const raw = isPlaying ? anchorPosMs + (performance.now() - anchorPerfMs) : anchorPosMs;
  return durationMs > 0 ? Math.min(Math.max(0, raw), durationMs) : Math.max(0, raw);
}

function effectiveMs(): number {
  return Math.max(0, rawNowMs() + userOffsetMs + fileOffsetMs);
}

const elTimeCur = document.getElementById("time-cur")!;
const elTimeDur = document.getElementById("time-dur")!;
const elSeekFill = document.getElementById("seek-fill")!;
let lastProgressPaint = 0;

function paintProgress(now: number) {
  if (now - lastProgressPaint < 180) return;
  lastProgressPaint = now;
  const cur = rawNowMs();
  elTimeCur.textContent = fmtMMSS(cur);
  elTimeDur.textContent = fmtMMSS(durationMs);
  const pct = durationMs > 0 ? Math.min(100, Math.max(0, (cur / durationMs) * 100)) : 0;
  elSeekFill.style.width = `${pct.toFixed(2)}%`;
}

function canRenderNow(): boolean {
  return pluginEnabled && !smtcOnly && isVisible && !document.hidden && isIntersecting;
}

function perfFrameMinIntervalMs(): number {
  if (perfMode === "Eco") return 31; // ~30 FPS cap
  if (perfMode === "Balanced") return 15; // ~60 FPS cap
  return 0; // Ultra: native refresh
}

function tick(now: number) {
  rafId = 0;
  if (!canRenderNow()) return;

  const minStep = perfFrameMinIntervalMs();
  if (minStep === 0 || now - lastUpdatePaintMs >= minStep) {
    const delta = Math.min(Math.max(now - lastFrameMs, 1), 66);
    lastFrameMs = now;
    lastUpdatePaintMs = now;

    const eff = Math.round(effectiveMs());
    player.setCurrentTime?.(eff, false);
    player.update?.(delta);
    paintProgress(now);
  }

  if (isPlaying || now - anchorPerfMs < 1200) {
    rafId = requestAnimationFrame(tick);
  }
}

function syncEngineRunState() {
  if (canRenderNow() && isPlaying) {
    player.resume?.();
    if (dynamicBgOn && perfMode !== "Eco") {
      ensureBackground()?.resume?.();
    } else {
      background?.pause?.();
    }
    wakeLoop();
  } else {
    player.pause?.();
    background?.pause?.();
    if (!canRenderNow() && rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
  }
}

function wakeLoop() {
  if (!canRenderNow() || rafId !== 0) return;
  lastFrameMs = performance.now();
  rafId = requestAnimationFrame(tick);
}

document.addEventListener("visibilitychange", syncEngineRunState);
if (typeof IntersectionObserver !== "undefined") {
  const obs = new IntersectionObserver(
    (entries) => {
      const visibleEntry = entries.some((e) => e.isIntersecting);
      isIntersecting = visibleEntry;
      syncEngineRunState();
    },
    { threshold: 0.01 }
  );
  obs.observe(document.getElementById("stage") || document.body);
}

player.addEventListener?.("line-click", (e: any) => {
  const line = e?.line?.getLine?.();
  if (line && typeof line.startTime === "number") {
    const target = Math.max(0, Math.round(line.startTime - userOffsetMs - fileOffsetMs));
    post({ action: "seek", ms: target });
  }
});

document.getElementById("stage")!.addEventListener(
  "wheel",
  (e: WheelEvent) => {
    if (e.shiftKey) {
      e.preventDefault();
      post({ action: "adjust_offset", delta_ms: e.deltaY < 0 ? 100 : -100 });
    }
  },
  { passive: false }
);

let toastTimer: number | undefined;
const elToast = document.getElementById("toast")!;
function showToast(msg: string) {
  if (!msg) return;
  elToast.textContent = msg;
  elToast.classList.remove("hidden");
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => elToast.classList.add("hidden"), 2400);
}

const elCoverImg = document.getElementById("cover-img") as HTMLImageElement;
const elTitle = document.getElementById("track-title")!;
const elSub = document.getElementById("track-sub")!;
const elSourceBadge = document.getElementById("source-badge")!;
const elOffsetBadge = document.getElementById("offset-badge")!;
const elEmpty = document.getElementById("empty-state")!;
const elEmptyMsg = document.getElementById("empty-msg")!;
const elEmptySub = document.getElementById("empty-sub")!;
const elBtnPlay = document.getElementById("btn-play")!;
const elBtnDesktop = document.getElementById("btn-desktop")!;
const elBtnUnlock = document.getElementById("btn-unlock")!;
const elBtnSec = document.getElementById("btn-sec")!;
const elCtrlBar = document.getElementById("control-bar")!;
const elBtnPower = document.getElementById("btn-power")!;
const elBtnResumePlugin = document.getElementById("btn-resume-plugin")!;
const elBtnExitSmtcOnly = document.getElementById("btn-exit-smtc-only")!;
let pluginEnabled = true;
let smtcOnly = false;

function applySnapshot(s: SnapshotMsg) {
  lastTrackTitle = s.title || "";
  lastTrackArtist = s.artist || "";

  elTitle.textContent = s.title || "JRiver 中文歌词";
  const subParts = [s.artist, s.album, s.spec].filter(Boolean);
  elSub.textContent = subParts.length ? subParts.join(" · ") : "等待 JRiver 播放曲目...";

  if (cfg.smtcOnly && cfg.pluginEnabled !== false) {
    elSourceBadge.textContent = "仅 SMTC";
    elSourceBadge.classList.remove("hidden");
  } else if (s.sourceBadge && s.sourceBadge !== "无歌词") {
    elSourceBadge.textContent = s.sourceBadge;
    elSourceBadge.classList.remove("hidden");
  } else {
    elSourceBadge.classList.add("hidden");
  }

  if (s.offsetMs !== 0 && !cfg.smtcOnly) {
    elOffsetBadge.textContent = `${s.offsetMs > 0 ? "+" : ""}${(s.offsetMs / 1000).toFixed(1)}s`;
    elOffsetBadge.classList.remove("hidden");
  } else {
    elOffsetBadge.classList.add("hidden");
  }

  if (s.statusHint) showToast(s.statusHint);

  const coverKey = `${s.hasCover ? 1 : 0}:${s.coverVersion}`;
  let coverUpdated = false;
  if (coverKey !== lastCoverKey) {
    lastCoverKey = coverKey;
    coverUpdated = true;
    if (s.hasCover) {
      const url = `https://cover.jriver.local/art?v=${s.coverVersion}`;
      elCoverImg.onload = () => elCoverImg.classList.add("loaded");
      elCoverImg.onerror = () => elCoverImg.classList.remove("loaded");
      elCoverImg.src = url;
      lastAppliedBgUrl = url;
    } else {
      elCoverImg.classList.remove("loaded");
      elCoverImg.removeAttribute("src");
      lastAppliedBgUrl = fallbackCoverUrl;
    }
  }

  const wasPlaying = isPlaying;
  isPlaying = s.state === 2;
  durationMs = s.durationMs || 0;
  const docKeyNext = `${s.docVersion}:${s.cfg.secondaryMode}:${s.cfg.enableKaraoke}:${s.isInstrumental}:${s.cfg.autoT2s}`;
  if (!isPlaying || !wasPlaying || docKeyNext !== lastDocKey || Math.abs((s.posMs || 0) - rawNowMs()) > 160) {
    anchorPosMs = s.posMs || 0;
    anchorPerfMs = performance.now();
  }
  userOffsetMs = s.offsetMs || 0;
  fileOffsetMs = s.fileOffsetMs || 0;
  elBtnPlay.textContent = isPlaying ? "⏸" : "▶";
  paintProgress(performance.now() + 999);

  pluginEnabled = cfg.pluginEnabled !== false;
  smtcOnly = !!cfg.smtcOnly;
  document.body.classList.toggle("plugin-paused", !pluginEnabled);
  document.body.classList.toggle("smtc-only", pluginEnabled && smtcOnly);
  elBtnPower.classList.toggle("active", pluginEnabled);
  elBtnPower.classList.toggle("off", !pluginEnabled);
  elBtnPower.title = pluginEnabled ? "总开关：点击暂停插件功能" : "总开关：点击恢复插件功能";
  if (!pluginEnabled) {
    elSub.textContent = "插件功能已暂停 · 可随时点击电源按钮恢复";
  }

  perfMode = cfg.perfMode || "Eco";
  document.body.classList.toggle("perf-eco", perfMode === "Eco");
  document.body.classList.toggle("perf-balanced", perfMode === "Balanced");
  document.body.classList.toggle("perf-ultra", perfMode === "Ultra");

  document.documentElement.style.setProperty("--accent", cfg.accentHex || "#5ce1e6");
  const fontDelta = (cfg.panelFontSize || 18) - 18;
  lyricHost.style.setProperty("--amll-lp-font-size", `clamp(24px, calc(4.3vh + ${fontDelta}px), 54px)`);
  elBtnSec.textContent = cfg.secondaryLabel || "智能译文";
  elBtnDesktop.classList.toggle("active", pluginEnabled && !smtcOnly && cfg.desktopEnabled);
  elBtnUnlock.classList.toggle("hidden", !(pluginEnabled && !smtcOnly && cfg.desktopEnabled && cfg.desktopLocked));
  elCtrlBar.classList.toggle("hidden", !pluginEnabled || !cfg.showControlBar);

  const prevDynActive = dynamicBgOn && !!background;
  dynamicBgOn = !!cfg.amllDynamicBg;
  exportWordTags = !!cfg.exportWordTags;
  const wantWebGlBg = pluginEnabled && !smtcOnly && dynamicBgOn && perfMode !== "Eco";
  if (wantWebGlBg) {
    const bg = ensureBackground();
    bgHost.style.display = "block";
    if (bg) {
      if (perfMode === "Balanced") {
        bg.setFPS?.(24);
        bg.setRenderScale?.(0.45);
        bg.setFlowSpeed?.(1.15);
      } else {
        bg.setFPS?.(30);
        bg.setRenderScale?.(0.55);
        bg.setFlowSpeed?.(1.4);
      }
      if ((coverUpdated || !prevDynActive) && lastAppliedBgUrl) {
        bg.setAlbum?.(lastAppliedBgUrl, false);
      }
    }
  } else {
    bgHost.style.display = "none";
    background?.pause?.();
  }
  player.setEnableBlur?.(cfg.amllBlur);
  player.setEnableSpring?.(cfg.amllSpring);
  player.setEnableScale?.(cfg.amllScale);

  (document.getElementById("chk-plugin-enabled") as HTMLInputElement).checked = pluginEnabled;
  (document.getElementById("chk-smtc-only") as HTMLInputElement).checked = smtcOnly;
  (document.getElementById("chk-bg") as HTMLInputElement).checked = cfg.amllDynamicBg;
  (document.getElementById("chk-spring") as HTMLInputElement).checked = cfg.amllSpring;
  (document.getElementById("chk-blur") as HTMLInputElement).checked = cfg.amllBlur;
  (document.getElementById("chk-scale") as HTMLInputElement).checked = cfg.amllScale;
  (document.getElementById("chk-karaoke") as HTMLInputElement).checked = cfg.enableKaraoke;
  (document.getElementById("chk-prefer-karaoke") as HTMLInputElement).checked = cfg.preferKaraoke;
  (document.getElementById("chk-t2s") as HTMLInputElement).checked = cfg.autoT2s;
  (document.getElementById("chk-smtc") as HTMLInputElement).checked = cfg.smtcEnabled;
  (document.getElementById("chk-ctrlbar") as HTMLInputElement).checked = cfg.showControlBar;
  (document.getElementById("chk-export-word") as HTMLInputElement).checked = cfg.exportWordTags;
  (document.getElementById("chk-autosave") as HTMLInputElement).checked = cfg.autoSaveLrc;
  document.getElementById("btn-pin")?.classList.toggle("active", !!cfg.standaloneTopmost);

  document.querySelectorAll<HTMLElement>("#seg-perf .seg-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.perf === perfMode);
  });
  document.querySelectorAll<HTMLElement>("#seg-desk-layout .seg-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.layout === cfg.desktopLayoutMode);
  });
  document.querySelectorAll<HTMLElement>("#seg-desk-backdrop .seg-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.backdrop === cfg.desktopBackdropMode);
  });
  document.querySelectorAll<HTMLElement>("#swatch-accent .swatch-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.preset === cfg.accentPreset);
  });
  document.getElementById("desk-font-val")!.textContent = `${Math.round(cfg.desktopFontSize || 32)}px`;
  document.getElementById("set-desk-lock")!.textContent = cfg.desktopLocked ? "已锁定 (点击解锁)" : "锁定防误触";
  document.getElementById("set-desk-lock")!.classList.toggle("active", cfg.desktopLocked);

  const docKey = docKeyNext;
  const hasLines = !s.isInstrumental && Array.isArray(s.lines) && s.lines.length > 0;
  background?.setHasLyric?.(pluginEnabled && !smtcOnly && hasLines);

  if (!pluginEnabled) {
    elEmpty.classList.remove("hidden");
    elEmptyMsg.textContent = "插件功能已暂停";
    elEmptySub.textContent = "歌词匹配、桌面歌词、动态背景与 SMTC 广播已停止";
    elBtnResumePlugin.classList.remove("hidden");
    elBtnExitSmtcOnly.classList.add("hidden");
    lyricHost.classList.add("hidden");
  } else if (smtcOnly) {
    elEmpty.classList.remove("hidden");
    elEmptyMsg.textContent = "纯 SMTC 广播模式";
    elEmptySub.textContent = "仅向 Windows 系统及 BetterLyrics 等软件同步歌曲信息、封面与时间轴";
    elBtnResumePlugin.classList.add("hidden");
    elBtnExitSmtcOnly.classList.remove("hidden");
    lyricHost.classList.add("hidden");
  } else if (s.isInstrumental) {
    elBtnResumePlugin.classList.add("hidden");
    elBtnExitSmtcOnly.classList.add("hidden");
    elEmpty.classList.remove("hidden");
    elEmptyMsg.textContent = "♪ 纯音乐，请欣赏 ♪";
    elEmptySub.textContent = s.title || "";
    lyricHost.classList.add("hidden");
    if (docKey !== lastDocKey) {
      lastDocKey = docKey;
      player.setLyricLines?.([], 0);
      player.update?.(0);
    }
  } else if (!hasLines) {
    elBtnResumePlugin.classList.add("hidden");
    elBtnExitSmtcOnly.classList.add("hidden");
    elEmpty.classList.remove("hidden");
    lyricHost.classList.add("hidden");
    elEmptyMsg.textContent = s.isLoading
      ? "正在匹配歌词..."
      : s.title
        ? "暂未匹配到歌词"
        : "等待 JRiver 播放曲目...";
    elEmptySub.textContent = "点击右上角「搜词」可在线多源匹配或导入本地 .lrc / .ttml";
    if (docKey !== lastDocKey) {
      lastDocKey = docKey;
      player.setLyricLines?.([], 0);
      player.update?.(0);
    }
  } else {
    elBtnResumePlugin.classList.add("hidden");
    elBtnExitSmtcOnly.classList.add("hidden");
    elEmpty.classList.add("hidden");
    lyricHost.classList.remove("hidden");
    if (docKey !== lastDocKey) {
      lastDocKey = docKey;
      player.setLyricLines?.(s.lines, Math.round(effectiveMs()));
      player.update?.(0);
    }
  }

  syncEngineRunState();
  if (canRenderNow()) wakeLoop();
}

const elSearchDrawer = document.getElementById("search-drawer")!;
const elSettingsDrawer = document.getElementById("settings-drawer")!;
const elInpTitle = document.getElementById("inp-title") as HTMLInputElement;
const elInpArtist = document.getElementById("inp-artist") as HTMLInputElement;
const elSelSource = document.getElementById("sel-source") as HTMLSelectElement;
const elSearchStatus = document.getElementById("search-status")!;
const elCandList = document.getElementById("cand-list")!;
const elCandPreview = document.getElementById("cand-preview")!;

let allCandidates: SearchCandidate[] = [];
let selectedCandId = "";

function escapeHtml(s: string): string {
  return s.replace(/[&<>"']/g, (ch) =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch] || ch)
  );
}

function renderCandidates() {
  const filter = elSelSource.value;
  const shown = allCandidates.filter((c) => filter === "ALL" || c.sourceKey === filter);
  elCandList.innerHTML = "";
  if (!shown.length) {
    elCandPreview.textContent = "";
    selectedCandId = "";
    return;
  }
  if (!shown.some((c) => c.id === selectedCandId)) selectedCandId = shown[0].id;
  for (const c of shown) {
    const div = document.createElement("div");
    div.className = `cand-item${c.id === selectedCandId ? " selected" : ""}`;
    const tags = [c.source];
    if (c.hasTranslation) tags.push("译");
    if (c.hasRomanization) tags.push("音");
    if (c.hasKaraoke) tags.push("逐字");
    const dur = c.durationMs > 0 ? ` · ${fmtMMSS(c.durationMs)}` : "";
    div.innerHTML = `<div class="cand-title">${escapeHtml(c.title)}</div><div class="cand-sub">[${tags.join("·")}] ${escapeHtml(c.artist)}${dur}</div>`;
    div.onclick = () => {
      selectedCandId = c.id;
      renderCandidates();
    };
    div.ondblclick = () => {
      post({ action: "apply_candidate", id: c.id, save_lrc: false });
      elSearchDrawer.classList.add("hidden");
    };
    elCandList.appendChild(div);
  }
  const cur = shown.find((c) => c.id === selectedCandId);
  elCandPreview.textContent = cur ? cur.preview : "";
}

function openSearchDrawer() {
  elSettingsDrawer.classList.add("hidden");
  elSearchDrawer.classList.remove("hidden");
  elInpTitle.value = lastTrackTitle;
  elInpArtist.value = lastTrackArtist;
  elInpTitle.focus();
  if (lastTrackTitle || lastTrackArtist) {
    elSearchStatus.textContent = "正在多源并发搜索...";
    post({ action: "search", title: lastTrackTitle, artist: lastTrackArtist });
  }
}

document.getElementById("btn-power")!.onclick = () => post({ action: "toggle_plugin_enabled" });
document.getElementById("btn-resume-plugin")!.onclick = () => post({ action: "set_plugin_enabled", enabled: true });
document.getElementById("btn-exit-smtc-only")!.onclick = () => post({ action: "set_smtc_only", enabled: false });
document.getElementById("btn-search")!.onclick = openSearchDrawer;
document.getElementById("btn-close-search")!.onclick = () => elSearchDrawer.classList.add("hidden");
document.getElementById("btn-settings")!.onclick = () => {
  elSearchDrawer.classList.add("hidden");
  elSettingsDrawer.classList.toggle("hidden");
};
document.getElementById("btn-close-settings")!.onclick = () => elSettingsDrawer.classList.add("hidden");
document.getElementById("btn-sec")!.onclick = () => post({ action: "cycle_secondary_mode" });
document.getElementById("btn-desktop")!.onclick = () => post({ action: "toggle_desktop" });
document.getElementById("btn-unlock")!.onclick = () => post({ action: "toggle_desktop_lock" });
document.getElementById("btn-fullscreen")!.onclick = () => post({ action: "toggle_fullscreen" });
document.getElementById("btn-pin")!.onclick = () => post({ action: "toggle_standalone_topmost" });
document.getElementById("btn-win-min")!.onclick = () => post({ action: "win_minimize" });
document.getElementById("btn-win-max")!.onclick = () => post({ action: "win_maximize" });
document.getElementById("btn-win-close")!.onclick = () => post({ action: "win_close" });

const elTopbar = document.querySelector(".topbar") as HTMLElement;
if (isStandalone && elTopbar) {
  elTopbar.addEventListener("mousedown", (e: MouseEvent) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest("button, input, select, a")) return;
    e.preventDefault();
    post({ action: "drag_window" });
  });
  elTopbar.addEventListener("dblclick", (e: MouseEvent) => {
    if ((e.target as HTMLElement).closest("button, input, select, a")) return;
    post({ action: "win_maximize" });
  });
}

if (isStandalone) {
  const detectResizeEdge = (e: MouseEvent): { hit: number; cursor: string } | null => {
    const w = window.innerWidth;
    const h = window.innerHeight;
    if (w <= 0 || h <= 0) return null;
    const x = e.clientX;
    const y = e.clientY;
    const outerGrip = 6;
    const innerGrip = 10;
    const onControl = !!(e.target as HTMLElement | null)?.closest("button, input, select, a");
    const g = onControl ? outerGrip : innerGrip;

    const left = x <= g;
    const right = x >= w - g;
    const top = y <= g;
    const bottom = y >= h - g;
    if (left && top) return { hit: 13, cursor: "nwse-resize" };
    if (right && top) return { hit: 14, cursor: "nesw-resize" };
    if (left && bottom) return { hit: 16, cursor: "nesw-resize" };
    if (right && bottom) return { hit: 17, cursor: "nwse-resize" };
    if (left) return { hit: 10, cursor: "ew-resize" };
    if (right) return { hit: 11, cursor: "ew-resize" };
    if (top) return { hit: 12, cursor: "ns-resize" };
    if (bottom) return { hit: 15, cursor: "ns-resize" };
    return null;
  };

  let curResizeCursor = "";
  document.addEventListener("mousemove", (e: MouseEvent) => {
    const edge = detectResizeEdge(e);
    const nextCursor = edge ? edge.cursor : "";
    if (nextCursor !== curResizeCursor) {
      curResizeCursor = nextCursor;
      document.documentElement.style.cursor = nextCursor;
    }
  });
  document.addEventListener(
    "mousedown",
    (e: MouseEvent) => {
      if (e.button !== 0) return;
      const edge = detectResizeEdge(e);
      if (edge) {
        e.preventDefault();
        e.stopPropagation();
        post({ action: "resize_window", edge: edge.hit });
      }
    },
    true
  );
}

document.getElementById("btn-prev")!.onclick = () => post({ action: "prev" });
document.getElementById("btn-play")!.onclick = () => post({ action: "play_pause" });
document.getElementById("btn-next")!.onclick = () => post({ action: "next" });
document.getElementById("btn-off-minus")!.onclick = () => post({ action: "adjust_offset", delta_ms: -100 });
document.getElementById("btn-off-reset")!.onclick = () => post({ action: "reset_offset" });
document.getElementById("btn-off-plus")!.onclick = () => post({ action: "adjust_offset", delta_ms: 100 });
document.getElementById("btn-font-down")!.onclick = () => post({ action: "set_font_delta", delta: -2 });
document.getElementById("btn-font-up")!.onclick = () => post({ action: "set_font_delta", delta: 2 });

document.getElementById("seek-wrap")!.onclick = (e: MouseEvent) => {
  if (durationMs <= 0) return;
  const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
  const frac = Math.min(1, Math.max(0, (e.clientX - rect.left) / Math.max(1, rect.width)));
  post({ action: "seek", ms: Math.round(durationMs * frac) });
};

document.getElementById("btn-do-search")!.onclick = () => {
  elSearchStatus.textContent = "正在从 AMLL库 / 网易云 / QQ音乐 / 酷狗 / LRCLIB 搜索...";
  post({ action: "search", title: elInpTitle.value.trim(), artist: elInpArtist.value.trim() });
};
elInpTitle.onkeydown = elInpArtist.onkeydown = (e: KeyboardEvent) => {
  if (e.key === "Enter") document.getElementById("btn-do-search")!.click();
  if (e.key === "Escape") elSearchDrawer.classList.add("hidden");
};
elSelSource.onchange = renderCandidates;
document.getElementById("btn-import-local")!.onclick = () => post({ action: "import_local" });
document.getElementById("btn-refetch")!.onclick = () => {
  post({ action: "refetch" });
  elSearchDrawer.classList.add("hidden");
};
document.getElementById("btn-apply")!.onclick = () => {
  if (!selectedCandId) return;
  post({ action: "apply_candidate", id: selectedCandId, save_lrc: false });
  elSearchDrawer.classList.add("hidden");
};
document.getElementById("btn-apply-save")!.onclick = () => {
  if (!selectedCandId) return;
  post({ action: "apply_candidate", id: selectedCandId, save_lrc: true });
  elSearchDrawer.classList.add("hidden");
};

document.getElementById("chk-plugin-enabled")!.onchange = () => post({ action: "toggle_plugin_enabled" });
document.getElementById("chk-smtc-only")!.onchange = () => post({ action: "toggle_smtc_only" });
document.getElementById("chk-bg")!.onchange = () => post({ action: "toggle_amll_dynamic_bg" });
document.getElementById("chk-spring")!.onchange = () => post({ action: "toggle_amll_spring" });
document.getElementById("chk-blur")!.onchange = () => post({ action: "toggle_amll_blur" });
document.getElementById("chk-scale")!.onchange = () => post({ action: "toggle_amll_scale" });
document.getElementById("chk-karaoke")!.onchange = () => post({ action: "toggle_karaoke" });
document.getElementById("chk-prefer-karaoke")!.onchange = () => post({ action: "toggle_prefer_karaoke" });
document.getElementById("chk-t2s")!.onchange = () => post({ action: "toggle_auto_t2s" });
document.getElementById("chk-smtc")!.onchange = () => post({ action: "toggle_smtc" });
document.getElementById("chk-ctrlbar")!.onchange = () => post({ action: "toggle_control_bar" });
document.getElementById("chk-export-word")!.onchange = () => post({ action: "toggle_export_word_tags" });
document.getElementById("chk-autosave")!.onchange = () => post({ action: "toggle_auto_save" });

document.querySelectorAll<HTMLElement>("#seg-perf .seg-btn").forEach((b) => {
  b.onclick = () => post({ action: "set_perf_mode", mode: b.dataset.perf });
});
document.querySelectorAll<HTMLElement>("#seg-desk-layout .seg-btn").forEach((b) => {
  b.onclick = () => post({ action: "set_desktop_layout", mode: b.dataset.layout });
});
document.querySelectorAll<HTMLElement>("#seg-desk-backdrop .seg-btn").forEach((b) => {
  b.onclick = () => post({ action: "set_desktop_backdrop_mode", mode: b.dataset.backdrop });
});
document.querySelectorAll<HTMLElement>("#swatch-accent .swatch-btn").forEach((b) => {
  b.onclick = () => post({ action: "set_accent_preset", preset: b.dataset.preset });
});
document.getElementById("btn-desk-font-down")!.onclick = () => post({ action: "set_desktop_font_delta", delta: -2 });
document.getElementById("btn-desk-font-up")!.onclick = () => post({ action: "set_desktop_font_delta", delta: 2 });
document.getElementById("set-desk-lock")!.onclick = () => post({ action: "toggle_desktop_lock" });
document.getElementById("btn-save-lrc")!.onclick = () => post({ action: "save_sidecar", standard_only: !exportWordTags });
document.getElementById("btn-save-tag")!.onclick = () => post({ action: "save_tag", standard_only: !exportWordTags });

document.addEventListener("keydown", (e: KeyboardEvent) => {
  if (e.key === "Escape") {
    elSearchDrawer.classList.add("hidden");
    elSettingsDrawer.classList.add("hidden");
  }
});

window.chrome?.webview?.addEventListener("message", ({ data }) => {
  if (!data || typeof data !== "object") return;
  switch (data.type) {
    case "snapshot":
      applySnapshot(data as SnapshotMsg);
      break;
    case "clock": {
      const wasPlaying = isPlaying;
      isPlaying = data.state === 2;
      if (data.durationMs > 0) durationMs = data.durationMs;
      anchorPosMs = data.posMs || 0;
      anchorPerfMs = performance.now();
      elBtnPlay.textContent = isPlaying ? "⏸" : "▶";
      if (data.isSeek) player.setCurrentTime?.(Math.round(effectiveMs()), true);
      if (isPlaying !== wasPlaying) {
        syncEngineRunState();
      }
      paintProgress(performance.now() + 999);
      if (canRenderNow()) wakeLoop();
      break;
    }
    case "visibility": {
      isVisible = !!data.visible;
      syncEngineRunState();
      break;
    }
    case "open_search":
      openSearchDrawer();
      break;
    case "search_results":
      allCandidates = Array.isArray(data.candidates) ? data.candidates : [];
      elSearchStatus.textContent = data.loading
        ? "正在多源并发搜索..."
        : `找到 ${allCandidates.length} 条结果（双击行可直接应用）`;
      renderCandidates();
      break;
  }
});

post({ action: "ready" });