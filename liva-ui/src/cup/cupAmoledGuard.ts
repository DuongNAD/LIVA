/**
 * cupAmoledGuard.ts — Bộ bảo vệ chống lưu ảnh (burn-in) cho màn hình AMOLED Cốc Lyra (D49)
 * =========================================================================================
 * Màn hình DFR1262 trên Cốc Lyra là AMOLED 1080×2400; các phần tử sáng đứng cố định lâu sẽ
 * gây lưu ảnh. Bên cạnh `cupScreenDimmer.ts` (tối toàn màn khi vắng mặt), bộ bảo vệ này:
 * 1. Dịch toàn khung Cốc theo vòng tròn nhỏ mỗi vài phút (`AMOLED_PIXEL_SHIFT_INTERVAL_MS`),
 *    luôn bị kẹp cứng bởi trần bất biến `AMOLED_PIXEL_SHIFT_MAX_PX` và quay về gốc `(0, 0)`
 *    sau mỗi chu kỳ (`AMOLED_PIXEL_SHIFT_CYCLE_LENGTH` bước).
 * 2. Làm mờ dần các phần tử giao diện tĩnh (thanh trạng thái, nút đáy, biểu ngữ trạng thái)
 *    sau `AMOLED_STATIC_FADE_IDLE_MS` (5 phút) không có tương tác hay đổi trạng thái, và
 *    sáng lại tức thì khi người dùng chạm/phím hoặc trạng thái thay đổi.
 * 3. Khai báo hằng số nền đen thật `#000000` (`AMOLED_TRUE_BLACK_HEX`) cho hồ sơ `pi`.
 *
 * Chỉ áp dụng trên trang Cốc (`cup.html` / `CupApp.vue`); giao diện desktop không thay đổi.
 */

/** Trần cứng dịch điểm ảnh tối đa (px) theo cả trục x, trục y lẫn bán kính Euclidean. */
export const AMOLED_PIXEL_SHIFT_MAX_PX = 4;

/** Bán kính vòng tròn dịch điểm ảnh mặc định (px), đủ nhỏ để mắt thường không nhận ra. */
export const AMOLED_PIXEL_SHIFT_DEFAULT_RADIUS_PX = 3;

/** Chu kỳ dịch điểm ảnh mặc định (3 phút = 180 000 ms). */
export const AMOLED_PIXEL_SHIFT_INTERVAL_MS = 180_000;

/** Số điểm phân bố đều trên vòng tròn quanh gốc `(0, 0)` (mỗi bước cách nhau 45°). */
export const AMOLED_PIXEL_SHIFT_ORBIT_POINTS = 8;

/** Tổng số bước của 1 chu kỳ khép kín: bước 0 là gốc `(0, 0)`, bước 1..8 đi vòng tròn, bước 9 về lại gốc. */
export const AMOLED_PIXEL_SHIFT_CYCLE_LENGTH = AMOLED_PIXEL_SHIFT_ORBIT_POINTS + 1;

/** Thời gian không đổi trạng thái / không tương tác trước khi làm mờ phần tử tĩnh (5 phút = 300 000 ms). */
export const AMOLED_STATIC_FADE_IDLE_MS = 300_000;

/** Độ mờ phần tử tĩnh khi đang hoạt động / vừa có tương tác. */
export const AMOLED_STATIC_BRIGHT_OPACITY = 1;

/** Độ mờ phần tử tĩnh sau khi rảnh lâu để giảm tải điểm ảnh phụ AMOLED. */
export const AMOLED_STATIC_FADED_OPACITY = 0.42;

/** Mã màu nền đen tuyệt đối (tắt hoàn toàn điểm ảnh AMOLED) ở hồ sơ `pi`. */
export const AMOLED_TRUE_BLACK_HEX = '#000000';

export interface CupPixelShiftOffset {
  readonly x: number;
  readonly y: number;
}

export interface CupAmoledGuardSnapshot {
  /** Độ lệch ngang hiện tại (px), luôn thoả `|shiftX| <= AMOLED_PIXEL_SHIFT_MAX_PX`. */
  readonly shiftX: number;
  /** Độ lệch dọc hiện tại (px), luôn thoả `|shiftY| <= AMOLED_PIXEL_SHIFT_MAX_PX`. */
  readonly shiftY: number;
  /** Chỉ số bước hiện tại trong chu kỳ (`0..AMOLED_PIXEL_SHIFT_CYCLE_LENGTH - 1`; `0` là gốc). */
  readonly shiftStep: number;
  /** Số lần hoàn thành trọn vẹn một vòng và quay về gốc `(0, 0)`. */
  readonly completedCycles: number;
  /** `true` khi các phần tử tĩnh đã mờ sau khoảng rảnh `staticFadeIdleMs`. */
  readonly staticElementsFaded: boolean;
  /** Độ mờ áp cho phần tử tĩnh (`1` khi sáng, `fadedOpacity` khi mờ). */
  readonly staticElementsOpacity: number;
}

export interface CupAmoledGuardOptions {
  /** Chu kỳ dịch điểm ảnh (ms). Mặc định `AMOLED_PIXEL_SHIFT_INTERVAL_MS` (3 phút). */
  shiftIntervalMs?: number;
  /** Bán kính vòng tròn dịch điểm ảnh mong muốn (px). Luôn bị kẹp không vượt `maxShiftPx` & `AMOLED_PIXEL_SHIFT_MAX_PX`. */
  shiftRadiusPx?: number;
  /** Trần dịch điểm ảnh (px). Không bao giờ được vượt trần cứng `AMOLED_PIXEL_SHIFT_MAX_PX`. */
  maxShiftPx?: number;
  /** Thời gian rảnh trước khi làm mờ phần tử tĩnh (ms). Mặc định `AMOLED_STATIC_FADE_IDLE_MS` (5 phút). */
  staticFadeIdleMs?: number;
  /** Độ mờ mục tiêu cho phần tử tĩnh khi rảnh (kẹp trong `[0.15, 1]`). */
  fadedOpacity?: number;
  /** Tự khởi chạy bộ đếm ngay khi khởi tạo (mặc định `true`). */
  autoStart?: boolean;
  onChange?: (snapshot: CupAmoledGuardSnapshot) => void;
}

function normalizeZero(n: number): number {
  return Object.is(n, -0) || n === 0 ? 0 : n;
}

function resolveHardCap(maxPx: number): number {
  if (!Number.isFinite(maxPx) || maxPx < 0) {
    return AMOLED_PIXEL_SHIFT_MAX_PX;
  }
  return Math.min(Math.floor(maxPx), AMOLED_PIXEL_SHIFT_MAX_PX);
}

/**
 * Kẹp độ lệch `(x, y)` không bao giờ vượt trần `AMOLED_PIXEL_SHIFT_MAX_PX`
 * (kẹp cả biên trục `|x|, |y|` lẫn bán kính Euclidean `hypot(x, y)`).
 */
export function clampPixelShiftOffset(
  x: number,
  y: number,
  maxPx: number = AMOLED_PIXEL_SHIFT_MAX_PX,
): CupPixelShiftOffset {
  const safeX = Number.isFinite(x) ? Math.round(x) : 0;
  const safeY = Number.isFinite(y) ? Math.round(y) : 0;
  const cap = resolveHardCap(maxPx);
  if (cap <= 0) {
    return { x: 0, y: 0 };
  }

  const dist = Math.hypot(safeX, safeY);
  if (dist <= cap) {
    return { x: normalizeZero(safeX), y: normalizeZero(safeY) };
  }

  const scale = cap / dist;
  const clampedX = Math.trunc(safeX * scale);
  const clampedY = Math.trunc(safeY * scale);
  return {
    x: normalizeZero(clampedX),
    y: normalizeZero(clampedY),
  };
}

/**
 * Tính toạ độ dịch điểm ảnh trên vòng tròn nhỏ tại bước `stepIndex`.
 * - Bước `0` (và mọi bội số của `AMOLED_PIXEL_SHIFT_CYCLE_LENGTH`): gốc `(0, 0)`.
 * - Bước `1..AMOLED_PIXEL_SHIFT_ORBIT_POINTS`: 8 hướng cách nhau 45° quanh gốc.
 */
export function computeCircularPixelShift(
  stepIndex: number,
  radiusPx: number = AMOLED_PIXEL_SHIFT_DEFAULT_RADIUS_PX,
  maxPx: number = AMOLED_PIXEL_SHIFT_MAX_PX,
): CupPixelShiftOffset {
  const safeStep = Number.isFinite(stepIndex) ? Math.trunc(stepIndex) : 0;
  const cyclePos =
    ((safeStep % AMOLED_PIXEL_SHIFT_CYCLE_LENGTH) + AMOLED_PIXEL_SHIFT_CYCLE_LENGTH) %
    AMOLED_PIXEL_SHIFT_CYCLE_LENGTH;
  if (cyclePos === 0) {
    return { x: 0, y: 0 };
  }

  const safeRadius = Number.isFinite(radiusPx) && radiusPx >= 0 ? radiusPx : AMOLED_PIXEL_SHIFT_DEFAULT_RADIUS_PX;
  const angle = ((cyclePos - 1) * 2 * Math.PI) / AMOLED_PIXEL_SHIFT_ORBIT_POINTS;
  const rawX = Math.round(safeRadius * Math.cos(angle));
  const rawY = Math.round(safeRadius * Math.sin(angle));
  return clampPixelShiftOffset(rawX, rawY, maxPx);
}

export class CupAmoledGuardController {
  private readonly shiftIntervalMs: number;
  private readonly shiftRadiusPx: number;
  private readonly maxShiftPx: number;
  private readonly staticFadeIdleMs: number;
  private readonly fadedOpacity: number;
  private readonly onChange?: (snapshot: CupAmoledGuardSnapshot) => void;

  private shiftStep = 0;
  private completedCycles = 0;
  private currentOffset: CupPixelShiftOffset = { x: 0, y: 0 };
  private staticElementsFaded = false;

  private shiftTimer: ReturnType<typeof setInterval> | null = null;
  private staticFadeTimer: ReturnType<typeof setTimeout> | null = null;
  private disposed = false;

  constructor(options: CupAmoledGuardOptions = {}) {
    this.shiftIntervalMs =
      typeof options.shiftIntervalMs === 'number' &&
      Number.isFinite(options.shiftIntervalMs) &&
      options.shiftIntervalMs > 0
        ? options.shiftIntervalMs
        : AMOLED_PIXEL_SHIFT_INTERVAL_MS;

    this.maxShiftPx = resolveHardCap(options.maxShiftPx ?? AMOLED_PIXEL_SHIFT_MAX_PX);
    const requestedRadius =
      typeof options.shiftRadiusPx === 'number' &&
      Number.isFinite(options.shiftRadiusPx) &&
      options.shiftRadiusPx >= 0
        ? options.shiftRadiusPx
        : AMOLED_PIXEL_SHIFT_DEFAULT_RADIUS_PX;
    this.shiftRadiusPx = requestedRadius;

    this.staticFadeIdleMs =
      typeof options.staticFadeIdleMs === 'number' &&
      Number.isFinite(options.staticFadeIdleMs) &&
      options.staticFadeIdleMs > 0
        ? options.staticFadeIdleMs
        : AMOLED_STATIC_FADE_IDLE_MS;

    const rawOpacity =
      typeof options.fadedOpacity === 'number' && Number.isFinite(options.fadedOpacity)
        ? options.fadedOpacity
        : AMOLED_STATIC_FADED_OPACITY;
    this.fadedOpacity = Math.min(1, Math.max(0.15, rawOpacity));
    this.onChange = options.onChange;

    if (options.autoStart !== false) {
      this.start();
    }
  }

  getSnapshot(): CupAmoledGuardSnapshot {
    return {
      shiftX: this.currentOffset.x,
      shiftY: this.currentOffset.y,
      shiftStep: this.shiftStep,
      completedCycles: this.completedCycles,
      staticElementsFaded: this.staticElementsFaded,
      staticElementsOpacity: this.staticElementsFaded
        ? this.fadedOpacity
        : AMOLED_STATIC_BRIGHT_OPACITY,
    };
  }

  /** Bắt đầu vòng dịch điểm ảnh định kỳ và bộ đếm làm mờ phần tử tĩnh (idempotent). */
  start(): void {
    if (this.disposed) return;
    if (this.shiftTimer === null) {
      this.shiftTimer = setInterval(() => {
        this.advanceShiftStep();
      }, this.shiftIntervalMs);
    }
    if (!this.staticElementsFaded && this.staticFadeTimer === null) {
      this.scheduleStaticFade();
    }
  }

  /** Dừng mọi bộ đếm mà không xoá trạng thái hiện tại. */
  stop(): void {
    if (this.shiftTimer !== null) {
      clearInterval(this.shiftTimer);
      this.shiftTimer = null;
    }
    this.clearStaticFadeTimer();
  }

  /** Ghi nhận tương tác người dùng (chạm, phím, bật mic): sáng lại phần tử tĩnh ngay và đặt lại bộ đếm rảnh. */
  notifyInteraction(): void {
    if (this.disposed) return;
    const wasFaded = this.staticElementsFaded;
    this.staticElementsFaded = false;
    this.scheduleStaticFade();
    if (wasFaded) {
      this.emit();
    }
  }

  /** Ghi nhận trạng thái hiển thị thay đổi (kết nối, mic, đang nghe): làm sáng lại để người dùng đọc rõ. */
  notifyStateChange(): void {
    this.notifyInteraction();
  }

  dispose(): void {
    this.disposed = true;
    this.stop();
  }

  private clearStaticFadeTimer(): void {
    if (this.staticFadeTimer !== null) {
      clearTimeout(this.staticFadeTimer);
      this.staticFadeTimer = null;
    }
  }

  private scheduleStaticFade(): void {
    this.clearStaticFadeTimer();
    this.staticFadeTimer = setTimeout(() => {
      this.staticFadeTimer = null;
      if (this.disposed || this.staticElementsFaded) return;
      this.staticElementsFaded = true;
      this.emit();
    }, this.staticFadeIdleMs);
  }

  private advanceShiftStep(): void {
    if (this.disposed) return;
    const nextStep = (this.shiftStep + 1) % AMOLED_PIXEL_SHIFT_CYCLE_LENGTH;
    if (nextStep === 0) {
      this.completedCycles += 1;
    }
    this.shiftStep = nextStep;
    this.currentOffset = computeCircularPixelShift(
      this.shiftStep,
      this.shiftRadiusPx,
      this.maxShiftPx,
    );
    this.emit();
  }

  private emit(): void {
    this.onChange?.(this.getSnapshot());
  }
}
