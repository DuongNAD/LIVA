/**
 * fixedLocomotionStep.ts — Bộ chạy bước cố định 120 Hz cho locomotion (U33)
 * ==========================================================================
 * Hàm thuần không đụng THREE.js hay DOM.
 *
 * Vì sao 1 / 120 s:
 * - Chia chẵn cho mọi tần số màn hình phổ biến (30 Hz = 4 bước, 60 Hz = 2 bước,
 *   120 Hz = 1 bước), nên tích phân vị trí & pha bước hoàn toàn tất định giữa
 *   30 / 60 / 120 Hz (|Δx| = 0).
 * - Có trần `MAX_FRAME_DELTA = 0.05 s` và `MAX_SUB_STEPS = 6` để chống vòng
 *   xoáy đuổi kịp (spiral-of-death) khi tab hoặc cửa sổ thức dậy sau khi bị dừng.
 * - Nội suy tuyến tính `prev → curr` theo phần dư `alpha = accumulator / dt`
 *   giúp hình hiển thị mượt ở cả các tần số không chia chẵn như 75 Hz / 144 Hz.
 */

export const FIXED_STEP_SECONDS = 1 / 120;
export const MAX_FRAME_DELTA = 0.05;
export const MAX_SUB_STEPS = 6;

const STEP_EPSILON = 1e-9;

let activeAlphaSink: ((alpha: number) => void) | null = null;

/**
 * U33d: Bắt phần dư nội suy `alpha` từ `FixedLocomotionStepper.advance()` chạy đồng bộ
 * trong callback khung hình (dùng cho đường dự phòng mà không cần sửa `VRMEngine.vue`).
 */
export function captureFixedStepAlpha(
  fn: () => void,
  onAlpha: (alpha: number) => void,
): void {
  const previous = activeAlphaSink;
  activeAlphaSink = onAlpha;
  try {
    fn();
  } finally {
    activeAlphaSink = previous;
  }
}

export interface FixedStepPosition {
  x: number;
  y: number;
  stepDistance?: number;
}

export interface FixedStepResult<TSnap extends FixedStepPosition> {
  /** Số bước cố định 1/120 s đã chạy trong khung hình này. */
  steps: number;
  /** Phần dư tích luỹ chuẩn hoá [0, 1] sau khi chạy hết các bước cố định. */
  alpha: number;
  /** Vị trí hiển thị đã nội suy mượt giữa trạng thái trước và hiện tại. */
  interpolated: { x: number; y: number };
  /** Ảnh chụp mô phỏng mới nhất sau bước cố định cuối cùng. */
  latest: TSnap;
  /** Tổng quãng đường mặt phẳng đã đi trong khung hình này. */
  totalDistance: number;
}

export interface FixedLocomotionStepper<TSnap extends FixedStepPosition> {
  advance: (frameDelta: number) => FixedStepResult<TSnap>;
  /** Đặt lại vị trí tức thì (teleport / reset), xoá sạch bộ tích luỹ và độ trễ nội suy. */
  snapTo: (snapshot: TSnap) => void;
  getAccumulator: () => number;
  getLatest: () => TSnap;
}

export function createFixedLocomotionStepper<TSnap extends FixedStepPosition>(
  stepFn: (fixedDelta: number) => TSnap,
  initialSnapshot: TSnap,
): FixedLocomotionStepper<TSnap> {
  let accumulator = 0;
  let previousPos: { x: number; y: number } = { x: initialSnapshot.x, y: initialSnapshot.y };
  let latest: TSnap = initialSnapshot;

  function snapTo(snapshot: TSnap) {
    accumulator = 0;
    previousPos = { x: snapshot.x, y: snapshot.y };
    latest = snapshot;
    activeAlphaSink?.(1);
  }

  function advance(frameDelta: number): FixedStepResult<TSnap> {
    const safeDelta = Number.isFinite(frameDelta) && frameDelta > 0
      ? Math.min(frameDelta, MAX_FRAME_DELTA)
      : 0;
    accumulator += safeDelta;

    let steps = 0;
    let totalDistance = 0;
    while (accumulator >= FIXED_STEP_SECONDS - STEP_EPSILON && steps < MAX_SUB_STEPS) {
      const prevX = latest.x;
      const prevY = latest.y;
      previousPos = { x: prevX, y: prevY };
      latest = stepFn(FIXED_STEP_SECONDS);
      const stepDist = typeof latest.stepDistance === "number" && Number.isFinite(latest.stepDistance)
        ? Math.max(0, latest.stepDistance)
        : Math.hypot(latest.x - prevX, latest.y - prevY);
      totalDistance += stepDist;
      accumulator = Math.max(0, accumulator - FIXED_STEP_SECONDS);
      steps += 1;
    }

    if (steps >= MAX_SUB_STEPS && accumulator > FIXED_STEP_SECONDS) {
      accumulator = FIXED_STEP_SECONDS;
    }

    // Nội suy chuẩn Glenn Fiedler: luôn pha tuyến tính giữa `previousPos` và `latest`
    // theo phần dư `alpha = accumulator / FIXED_STEP_SECONDS` để bảo đảm đơn điệu C0
    // trên mọi tần số màn hình (30 / 60 / 75 / 120 / 144 Hz), không bao giờ nhảy lùi.
    const alpha = Math.min(1, Math.max(0, accumulator / FIXED_STEP_SECONDS));
    activeAlphaSink?.(alpha);
    const interpolated = {
      x: previousPos.x + (latest.x - previousPos.x) * alpha,
      y: previousPos.y + (latest.y - previousPos.y) * alpha,
    };

    return {
      steps,
      alpha,
      interpolated,
      latest,
      totalDistance,
    };
  }

  return {
    advance,
    snapTo,
    getAccumulator: () => accumulator,
    getLatest: () => latest,
  };
}
