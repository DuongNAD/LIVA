/**
 * cupFpsMonitor.ts — Bộ đọc số liệu FPS thật trên `cup.html` (M47)
 * =================================================================
 * Bật tuỳ chọn qua query `?fps=1` (mặc định TẮT — 0 chi phí khi không bật).
 * Đọc trực tiếp thông điệp `FPS_METRICS` (`currentFps`, `frameTimeMs`, `drawCalls`)
 * do `avatarWorker.ts` phát mỗi giây (đếm số lần VẼ THẬT sau khi qua trần FPS,
 * KHÔNG đếm số lần gọi `requestAnimationFrame` vốn luôn ~50 trên màn 50 Hz).
 *
 * Chỉ sống trong `liva-ui/src/cup/**` để không đụng vào 5 tệp đang sửa trên nhánh `liva-body`.
 */

import { logger } from '../utils/logger';
import {
  CupFpsWindowRecorder,
  formatCupFpsWindowLogLine,
  parseCupFpsWindowSeconds,
  type CupFpsWindowListener,
  type CupFpsWindowSnapshot,
} from './cupFpsWindow';

export interface CupFpsSample {
  readonly currentFps: number;
  readonly frameTimeMs: number;
  readonly drawCalls: number;
  readonly frameIntervalMs: number;
  readonly receivedAtMs: number;
}

export interface CupFpsSnapshot {
  readonly currentFps: number;
  readonly frameTimeMs: number;
  readonly drawCalls: number;
  readonly frameIntervalMs: number;
  readonly p95FrameIntervalMs: number;
  readonly p95RenderMs: number;
  readonly minFps: number;
  readonly sampleCount: number;
  readonly updatedAtMs: number;
}

export type CupFpsListener = (snapshot: CupFpsSnapshot | null) => void;

export const CUP_FPS_QUERY_PARAM = 'fps';
export const CUP_FPS_WINDOW_SIZE = 60;
const CUP_FPS_LOG_EVERY_N_SAMPLES = 5;

const ENABLED_VALUES = new Set(['1', 'true', 'on', 'yes']);

/** Kiểm tra xem cờ `?fps=1` (hoặc `true`/`on`/`yes`) có được bật trên URL hay không. Mặc định `false`. */
export function isCupFpsHudEnabled(search?: string | null): boolean {
  const raw =
    search !== undefined
      ? search
      : typeof window !== 'undefined'
        ? (window.location?.search ?? '')
        : '';
  if (!raw) return false;
  const params = new URLSearchParams(raw);
  const val = params.get(CUP_FPS_QUERY_PARAM)?.trim().toLowerCase();
  return Boolean(val && ENABLED_VALUES.has(val));
}

/** Tính bách phân vị thứ 95 (nearest-rank) trên mảng số hữu hạn dương; mảng rỗng trả `0`. */
export function computeP95Ms(values: readonly number[]): number {
  const clean = values.filter((v) => typeof v === 'number' && Number.isFinite(v) && v >= 0);
  if (clean.length === 0) return 0;
  clean.sort((a, b) => a - b);
  const idx = Math.min(clean.length - 1, Math.max(0, Math.ceil(clean.length * 0.95) - 1));
  return Math.round(clean[idx] * 10) / 10;
}

/** Kiểm tra và trích xuất thông điệp `FPS_METRICS` hợp lệ do `avatarWorker.ts` phát ra. */
export function parseWorkerFpsMetricsMessage(
  data: unknown,
  nowMs: number = Date.now(),
): CupFpsSample | null {
  if (!data || typeof data !== 'object') return null;
  const rec = data as Record<string, unknown>;
  if (rec.type !== 'FPS_METRICS') return null;

  const currentFps = rec.currentFps;
  const frameTimeMs = rec.frameTimeMs;
  const drawCalls = rec.drawCalls;
  if (
    typeof currentFps !== 'number' ||
    !Number.isFinite(currentFps) ||
    currentFps < 0 ||
    typeof frameTimeMs !== 'number' ||
    !Number.isFinite(frameTimeMs) ||
    frameTimeMs < 0 ||
    typeof drawCalls !== 'number' ||
    !Number.isFinite(drawCalls) ||
    drawCalls < 0
  ) {
    return null;
  }

  const frameIntervalMs =
    currentFps > 0 ? Math.round((1000 / currentFps) * 10) / 10 : 0;

  return {
    currentFps: Math.round(currentFps * 10) / 10,
    frameTimeMs: Math.round(frameTimeMs * 10) / 10,
    drawCalls: Math.round(drawCalls),
    frameIntervalMs,
    receivedAtMs: nowMs,
  };
}

/** Định dạng ngắn gọn một dòng hiển thị ở góc màn hình `cup.html?fps=1`. */
export function formatCupFpsHudLine(snapshot: CupFpsSnapshot | null): string {
  if (!snapshot) {
    return 'FPS: chờ worker…';
  }
  return (
    `${Math.round(snapshot.currentFps)} FPS` +
    ` · p95 ${snapshot.p95FrameIntervalMs.toFixed(1)}ms/khung` +
    ` · vẽ ${snapshot.frameTimeMs.toFixed(1)}ms` +
    ` · dc ${snapshot.drawCalls}`
  );
}

/** Bộ gom số liệu trượt 60 giây cho `FPS_METRICS` từ worker (+ tuỳ chọn cửa sổ đo K74 `?fpswin=`). */
export class CupFpsMonitor {
  private readonly windowSize: number;
  private readonly samples: CupFpsSample[] = [];
  private readonly listeners = new Set<CupFpsListener>();
  private readonly windowListeners = new Set<CupFpsWindowListener>();
  private latestSnapshot: CupFpsSnapshot | null = null;
  private windowRecorder: CupFpsWindowRecorder | null = null;
  private totalCount = 0;

  constructor(windowSize: number = CUP_FPS_WINDOW_SIZE) {
    this.windowSize = Math.max(1, Math.floor(windowSize));
  }

  configureWindow(durationSec: number | null): CupFpsWindowSnapshot | null {
    if (durationSec === null || !Number.isFinite(durationSec) || durationSec < 1) {
      this.windowRecorder = null;
      for (const listener of this.windowListeners) {
        listener(null);
      }
      return null;
    }
    this.windowRecorder = new CupFpsWindowRecorder(durationSec);
    const snap = this.windowRecorder.getSnapshot();
    for (const listener of this.windowListeners) {
      listener(snap);
    }
    return snap;
  }

  getWindowSnapshot(): CupFpsWindowSnapshot | null {
    return this.windowRecorder ? this.windowRecorder.getSnapshot() : null;
  }

  subscribeWindow(listener: CupFpsWindowListener): () => void {
    this.windowListeners.add(listener);
    listener(this.getWindowSnapshot());
    return () => {
      this.windowListeners.delete(listener);
    };
  }

  recordSample(sample: CupFpsSample): CupFpsSnapshot {
    this.samples.push(sample);
    if (this.samples.length > this.windowSize) {
      this.samples.shift();
    }
    this.totalCount += 1;

    const intervals = this.samples
      .map((s) => s.frameIntervalMs)
      .filter((ms) => ms > 0);
    const renders = this.samples.map((s) => s.frameTimeMs);
    let minFps = sample.currentFps;
    for (const s of this.samples) {
      if (s.currentFps < minFps) minFps = s.currentFps;
    }

    const snap: CupFpsSnapshot = {
      currentFps: sample.currentFps,
      frameTimeMs: sample.frameTimeMs,
      drawCalls: sample.drawCalls,
      frameIntervalMs: sample.frameIntervalMs,
      p95FrameIntervalMs: computeP95Ms(intervals),
      p95RenderMs: computeP95Ms(renders),
      minFps,
      sampleCount: this.totalCount,
      updatedAtMs: sample.receivedAtMs,
    };
    this.latestSnapshot = snap;
    for (const listener of this.listeners) {
      listener(snap);
    }
    if (this.windowRecorder) {
      const winSnap = this.windowRecorder.recordSample(sample);
      for (const listener of this.windowListeners) {
        listener(winSnap);
      }
    }
    return snap;
  }

  getSnapshot(): CupFpsSnapshot | null {
    return this.latestSnapshot;
  }

  subscribe(listener: CupFpsListener): () => void {
    this.listeners.add(listener);
    listener(this.latestSnapshot);
    return () => {
      this.listeners.delete(listener);
    };
  }

  reset(): void {
    this.samples.length = 0;
    this.totalCount = 0;
    this.latestSnapshot = null;
    this.windowRecorder = null;
    for (const listener of this.listeners) {
      listener(null);
    }
    for (const listener of this.windowListeners) {
      listener(null);
    }
  }
}

const singletonMonitor = new CupFpsMonitor();

export function getCupFpsMonitor(): CupFpsMonitor {
  return singletonMonitor;
}

type WorkerConstructorLike = new (scriptURL: string | URL, options?: WorkerOptions) => Worker;

interface GlobalWithCupFps {
  Worker?: WorkerConstructorLike;
  __LIVA_CUP_FPS__?: CupFpsSnapshot | null;
  __LIVA_CUP_FPS_WINDOW__?: CupFpsWindowSnapshot | null;
}

let installedUninstall: (() => void) | null = null;

/**
 * Cài bộ nghe thụ động thông điệp `FPS_METRICS` của Web Worker **CHỈ khi `?fps=1` được bật**.
 * Khi kèm `&fpswin=<giây>` (ví dụ `?fps=1&fpswin=600`), tự cấu hình bộ ghi cửa sổ thời gian K74.
 * Khi tắt (mặc định): trả `null` ngay lập tức, không bọc `globalThis.Worker` và không tạo chi phí chạy nền.
 * Khi bật: trả hàm `uninstall()` để gỡ bọc sạch sẽ (chủ yếu dùng trong unit test).
 */
export function installCupFpsMonitorIfEnabled(options?: {
  search?: string | null;
  target?: GlobalWithCupFps;
  monitor?: CupFpsMonitor;
  log?: (line: string) => void;
  now?: () => number;
}): (() => void) | null {
  if (!isCupFpsHudEnabled(options?.search)) {
    return null;
  }

  const target: GlobalWithCupFps = options?.target ?? (globalThis as unknown as GlobalWithCupFps);
  const monitor = options?.monitor ?? singletonMonitor;
  const logFn = options?.log ?? ((line: string) => logger.info('[CupFPS]', line));
  const nowFn = options?.now ?? (() => Date.now());

  if (!options?.target && installedUninstall) {
    return installedUninstall;
  }

  const windowSec = parseCupFpsWindowSeconds(options?.search);
  if (windowSec !== null) {
    target.__LIVA_CUP_FPS_WINDOW__ = monitor.configureWindow(windowSec);
  }

  const OriginalWorker = target.Worker;
  target.__LIVA_CUP_FPS__ = monitor.getSnapshot();

  const attachMessageTap = (worker: Worker) => {
    if (typeof worker.addEventListener !== 'function') return;
    worker.addEventListener('message', (ev: MessageEvent) => {
      const sample = parseWorkerFpsMetricsMessage(ev?.data, nowFn());
      if (!sample) return;
      const wasCompleted = monitor.getWindowSnapshot()?.status === 'completed';
      const snap = monitor.recordSample(sample);
      target.__LIVA_CUP_FPS__ = snap;
      const winSnap = monitor.getWindowSnapshot();
      if (winSnap) {
        target.__LIVA_CUP_FPS_WINDOW__ = winSnap;
        if (!wasCompleted && winSnap.status === 'completed') {
          logFn(`[CupFPS] ${formatCupFpsWindowLogLine(winSnap)}`);
        }
      }
      if (snap.sampleCount === 1 || snap.sampleCount % CUP_FPS_LOG_EVERY_N_SAMPLES === 0) {
        logFn(
          `[CupFPS] #${snap.sampleCount} ${formatCupFpsHudLine(snap)} (min=${Math.round(snap.minFps)} FPS, p95_draw=${snap.p95RenderMs.toFixed(1)}ms)`,
        );
      }
    });
  };

  if (typeof OriginalWorker === 'function') {
    class CupFpsObservingWorker extends OriginalWorker {
      constructor(scriptURL: string | URL, workerOptions?: WorkerOptions) {
        super(scriptURL, workerOptions);
        attachMessageTap(this);
      }
    }
    target.Worker = CupFpsObservingWorker;
  }

  const uninstall = () => {
    if (typeof OriginalWorker === 'function') {
      target.Worker = OriginalWorker;
    }
    delete target.__LIVA_CUP_FPS__;
    delete target.__LIVA_CUP_FPS_WINDOW__;
    monitor.configureWindow(null);
    if (!options?.target && installedUninstall === uninstall) {
      installedUninstall = null;
    }
  };

  if (!options?.target) {
    installedUninstall = uninstall;
  }
  return uninstall;
}
