/**
 * cupFpsWindow.ts — Bộ thống kê FPS theo cửa sổ thời gian cho K74 (`?fps=1&fpswin=600`)
 * ====================================================================================
 * Thuần TypeScript (không phụ thuộc Vue/DOM, không gọi mạng, không dùng `requestAnimationFrame`).
 * Gom đúng các mẫu `FPS_METRICS` thật do `avatarWorker.ts` phát qua `cupFpsMonitor.ts`.
 *
 * - Mặc định TẮT: chỉ bật khi URL có cả `?fps=1` (hoặc `true`/`on`/`yes`) lẫn `&fpswin=<giây>`.
 * - Khi hết cửa sổ thời gian (ví dụ 600 giây = 10 phút), đóng băng bảng tổng kết gồm:
 *   số mẫu, FPS (p50, min), thời gian khung `frameIntervalMs` (p50, p95, max),
 *   và thời gian vẽ `frameTimeMs` (p50, p95, max) để đọc trực tiếp hoặc chụp `grim`.
 */

import type { CupFpsSample } from './cupFpsMonitor';

export const CUP_FPS_WINDOW_QUERY_PARAM = 'fpswin';
export const CUP_FPS_WINDOW_MIN_SEC = 1;
export const CUP_FPS_WINDOW_MAX_SEC = 86_400;
export const CUP_FPS_WINDOW_MAX_SAMPLES = 90_000;

export type CupFpsWindowStatus = 'waiting' | 'collecting' | 'completed';

export interface CupFpsWindowStats {
  readonly sampleCount: number;
  readonly validFrameIntervalCount: number;
  readonly fpsP50: number;
  readonly fpsMin: number;
  readonly frameIntervalP50Ms: number;
  readonly frameIntervalP95Ms: number;
  readonly frameIntervalMaxMs: number;
  readonly renderTimeP50Ms: number;
  readonly renderTimeP95Ms: number;
  readonly renderTimeMaxMs: number;
}

export interface CupFpsWindowSnapshot {
  readonly status: CupFpsWindowStatus;
  readonly durationSec: number;
  readonly elapsedSec: number;
  readonly remainingSec: number;
  readonly startedAtMs: number | null;
  readonly completedAtMs: number | null;
  readonly stats: CupFpsWindowStats;
}

export type CupFpsWindowListener = (snapshot: CupFpsWindowSnapshot | null) => void;

const POSITIVE_INT_RE = /^\d+$/;
const FPS_ENABLED_VALUES = new Set(['1', 'true', 'on', 'yes']);

function round1(value: number): number {
  return Math.round(value * 10) / 10;
}

/**
 * Đọc độ dài cửa sổ đo FPS (tính bằng giây) từ query URL (`?fps=1&fpswin=600`).
 *
 * Mặc định TẮT (`null`):
 * - Nếu thiếu `?fps=1` (hoặc `?fps=0`), luôn trả `null` để không tự bật HUD ngoài ý muốn.
 * - Nếu thiếu `fpswin`, hoặc `fpswin` không phải số nguyên dương (`>= 1`), trả `null`.
 * - Giá trị lớn hơn `CUP_FPS_WINDOW_MAX_SEC` (86 400 s = 24 h) được kẹp về trần an toàn.
 */
export function parseCupFpsWindowSeconds(search?: string | null): number | null {
  const raw =
    search !== undefined
      ? search
      : typeof window !== 'undefined'
        ? (window.location?.search ?? '')
        : '';
  if (!raw) return null;

  const params = new URLSearchParams(raw);
  const fpsRaw = params.get('fps')?.trim().toLowerCase();
  if (!fpsRaw || !FPS_ENABLED_VALUES.has(fpsRaw)) {
    return null;
  }

  const winRaw = params.get(CUP_FPS_WINDOW_QUERY_PARAM)?.trim();
  if (!winRaw || !POSITIVE_INT_RE.test(winRaw)) {
    return null;
  }

  const parsed = Number.parseInt(winRaw, 10);
  if (!Number.isFinite(parsed) || parsed < CUP_FPS_WINDOW_MIN_SEC) {
    return null;
  }
  return Math.min(CUP_FPS_WINDOW_MAX_SEC, parsed);
}

/**
 * Tính bách phân vị thứ `percentile` (0..100, phương pháp nearest-rank) trên mảng số hữu hạn `>= 0`.
 * Mảng rỗng trả `0`. Kết quả làm tròn 1 chữ số thập phân.
 */
export function computePercentile(values: readonly number[], percentile: number): number {
  const clean = values.filter((v) => typeof v === 'number' && Number.isFinite(v) && v >= 0);
  if (clean.length === 0) return 0;
  clean.sort((a, b) => a - b);
  const clampedP = Math.min(100, Math.max(0, percentile));
  if (clampedP === 0) {
    return round1(clean[0]);
  }
  const idx = Math.min(clean.length - 1, Math.max(0, Math.ceil((clampedP / 100) * clean.length) - 1));
  return round1(clean[idx]);
}

/** Tạo thống kê rỗng khi chưa có mẫu `FPS_METRICS` nào. */
export function emptyCupFpsWindowStats(): CupFpsWindowStats {
  return {
    sampleCount: 0,
    validFrameIntervalCount: 0,
    fpsP50: 0,
    fpsMin: 0,
    frameIntervalP50Ms: 0,
    frameIntervalP95Ms: 0,
    frameIntervalMaxMs: 0,
    renderTimeP50Ms: 0,
    renderTimeP95Ms: 0,
    renderTimeMaxMs: 0,
  };
}

/**
 * Tính toàn bộ thống kê thuần cho một cửa sổ mẫu `FPS_METRICS`:
 * - `fpsP50`, `fpsMin`: từ `sample.currentFps` (hữu hạn `>= 0`).
 * - `frameIntervalP50Ms`, `frameIntervalP95Ms`, `frameIntervalMaxMs`: từ `sample.frameIntervalMs` (`> 0`).
 * - `renderTimeP50Ms`, `renderTimeP95Ms`, `renderTimeMaxMs`: từ `sample.frameTimeMs` (hữu hạn `>= 0`).
 */
export function computeCupFpsWindowStats(samples: readonly CupFpsSample[]): CupFpsWindowStats {
  if (samples.length === 0) {
    return emptyCupFpsWindowStats();
  }

  const fpsValues: number[] = [];
  const intervalValues: number[] = [];
  const renderValues: number[] = [];

  for (const s of samples) {
    if (typeof s.currentFps === 'number' && Number.isFinite(s.currentFps) && s.currentFps >= 0) {
      fpsValues.push(s.currentFps);
    }
    if (
      typeof s.frameIntervalMs === 'number' &&
      Number.isFinite(s.frameIntervalMs) &&
      s.frameIntervalMs > 0
    ) {
      intervalValues.push(s.frameIntervalMs);
    }
    if (typeof s.frameTimeMs === 'number' && Number.isFinite(s.frameTimeMs) && s.frameTimeMs >= 0) {
      renderValues.push(s.frameTimeMs);
    }
  }

  if (fpsValues.length === 0) {
    return emptyCupFpsWindowStats();
  }

  let fpsMin = fpsValues[0];
  for (const v of fpsValues) {
    if (v < fpsMin) fpsMin = v;
  }

  let intervalMax = 0;
  for (const v of intervalValues) {
    if (v > intervalMax) intervalMax = v;
  }

  let renderMax = 0;
  for (const v of renderValues) {
    if (v > renderMax) renderMax = v;
  }

  return {
    sampleCount: fpsValues.length,
    validFrameIntervalCount: intervalValues.length,
    fpsP50: computePercentile(fpsValues, 50),
    fpsMin: round1(fpsMin),
    frameIntervalP50Ms: computePercentile(intervalValues, 50),
    frameIntervalP95Ms: computePercentile(intervalValues, 95),
    frameIntervalMaxMs: round1(intervalMax),
    renderTimeP50Ms: computePercentile(renderValues, 50),
    renderTimeP95Ms: computePercentile(renderValues, 95),
    renderTimeMaxMs: round1(renderMax),
  };
}

/** Định dạng một dòng trạng thái tiến độ trong khi cửa sổ đo đang gom mẫu. */
export function formatCupFpsWindowProgressLine(snapshot: CupFpsWindowSnapshot): string {
  if (snapshot.status === 'waiting') {
    return `Đo ${snapshot.durationSec}s: chờ mẫu đầu…`;
  }
  if (snapshot.status === 'completed') {
    return `XONG ${snapshot.durationSec}s · ${snapshot.stats.sampleCount} mẫu`;
  }
  return (
    `Đo ${snapshot.elapsedSec}/${snapshot.durationSec}s` +
    ` · ${snapshot.stats.sampleCount} mẫu` +
    ` · p50 ${snapshot.stats.fpsP50.toFixed(1)} FPS`
  );
}

/**
 * Định dạng bảng tổng kết (4 dòng gọn, tương phản cao, đọc bằng mắt hoặc chụp `grim`)
 * sau khi cửa sổ đo kết thúc.
 */
export function formatCupFpsWindowSummaryLines(snapshot: CupFpsWindowSnapshot): readonly string[] {
  const { stats, durationSec } = snapshot;
  return [
    `TỔNG KẾT FPS (${durationSec}s · ${stats.sampleCount} mẫu)`,
    `FPS: p50 ${stats.fpsP50.toFixed(1)} · min ${stats.fpsMin.toFixed(1)}`,
    `Khung: p50 ${stats.frameIntervalP50Ms.toFixed(1)}ms · p95 ${stats.frameIntervalP95Ms.toFixed(1)}ms · max ${stats.frameIntervalMaxMs.toFixed(1)}ms`,
    `Vẽ: p50 ${stats.renderTimeP50Ms.toFixed(1)}ms · p95 ${stats.renderTimeP95Ms.toFixed(1)}ms · max ${stats.renderTimeMaxMs.toFixed(1)}ms`,
  ];
}

/** Định dạng một dòng log tổng kết cục bộ khi hoàn tất cửa sổ (không gửi đi đâu). */
export function formatCupFpsWindowLogLine(snapshot: CupFpsWindowSnapshot): string {
  const { stats, durationSec } = snapshot;
  return (
    `WINDOW_DONE dur=${durationSec}s samples=${stats.sampleCount}` +
    ` fps_p50=${stats.fpsP50.toFixed(1)} fps_min=${stats.fpsMin.toFixed(1)}` +
    ` frame_p50=${stats.frameIntervalP50Ms.toFixed(1)}ms frame_p95=${stats.frameIntervalP95Ms.toFixed(1)}ms frame_max=${stats.frameIntervalMaxMs.toFixed(1)}ms` +
    ` render_p50=${stats.renderTimeP50Ms.toFixed(1)}ms render_p95=${stats.renderTimeP95Ms.toFixed(1)}ms render_max=${stats.renderTimeMaxMs.toFixed(1)}ms`
  );
}

/**
 * Bộ ghi cửa sổ thời gian cố định (ví dụ 600 giây cho K74).
 *
 * - Đồng hồ cửa sổ bắt đầu tính từ mốc `receivedAtMs` của mẫu `FPS_METRICS` hợp lệ đầu tiên
 *   (tránh trừ mất thời gian worker nạp VRM).
 * - Khi `elapsedMs >= durationSec * 1000` (hoặc chạm trần an toàn `maxSamples`),
 *   cửa sổ chốt sang trạng thái `'completed'` và **đóng băng**: mọi mẫu đến sau bị bỏ qua
 *   để bảng tổng kết không bị trôi trước khi đọc mắt hoặc chụp `grim`.
 */
export class CupFpsWindowRecorder {
  readonly durationSec: number;
  private readonly durationMs: number;
  private readonly maxSamples: number;
  private readonly samples: CupFpsSample[] = [];
  private startedAtMs: number | null = null;
  private snapshot: CupFpsWindowSnapshot;

  constructor(durationSec: number, maxSamples: number = CUP_FPS_WINDOW_MAX_SAMPLES) {
    const safeSec = Number.isFinite(durationSec)
      ? Math.min(CUP_FPS_WINDOW_MAX_SEC, Math.max(CUP_FPS_WINDOW_MIN_SEC, Math.floor(durationSec)))
      : CUP_FPS_WINDOW_MIN_SEC;
    this.durationSec = safeSec;
    this.durationMs = safeSec * 1000;
    this.maxSamples = Math.max(1, Math.floor(maxSamples));
    this.snapshot = {
      status: 'waiting',
      durationSec: this.durationSec,
      elapsedSec: 0,
      remainingSec: this.durationSec,
      startedAtMs: null,
      completedAtMs: null,
      stats: emptyCupFpsWindowStats(),
    };
  }

  recordSample(sample: CupFpsSample): CupFpsWindowSnapshot {
    if (this.snapshot.status === 'completed') {
      return this.snapshot;
    }

    const ts = Number.isFinite(sample.receivedAtMs) ? sample.receivedAtMs : Date.now();
    if (this.startedAtMs === null) {
      this.startedAtMs = ts;
    }

    if (this.samples.length < this.maxSamples) {
      this.samples.push(sample);
    }

    const elapsedMs = Math.max(0, ts - this.startedAtMs);
    const stats = computeCupFpsWindowStats(this.samples);

    if (elapsedMs >= this.durationMs || this.samples.length >= this.maxSamples) {
      this.snapshot = {
        status: 'completed',
        durationSec: this.durationSec,
        elapsedSec: this.durationSec,
        remainingSec: 0,
        startedAtMs: this.startedAtMs,
        completedAtMs: ts,
        stats,
      };
      return this.snapshot;
    }

    const elapsedSec = Math.min(this.durationSec, Math.floor(elapsedMs / 1000));
    this.snapshot = {
      status: 'collecting',
      durationSec: this.durationSec,
      elapsedSec,
      remainingSec: Math.max(0, this.durationSec - elapsedSec),
      startedAtMs: this.startedAtMs,
      completedAtMs: null,
      stats,
    };
    return this.snapshot;
  }

  getSnapshot(): CupFpsWindowSnapshot {
    return this.snapshot;
  }

  isCompleted(): boolean {
    return this.snapshot.status === 'completed';
  }
}
