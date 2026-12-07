/**
 * cupGazeFilter.ts — Chiếu hình học & lọc nhiễu góc nhìn người xem cho màn Cốc (K81 / N43 bước 0)
 * ===============================================================================================
 * Module TypeScript thuần (không phụ thuộc Vue, DOM, MediaPipe, gateway hay 5 tệp avatar cấm):
 * 1. Chiếu tâm khuôn mặt chuẩn hoá `(centerX, centerY, faceWidth)` từ camera đặt trong nắp vỏ cốc
 *    sang góc nhìn `(yawDeg, pitchDeg)` có bù thị sai nắp–màn hình sau gương và góc nghiêng camera.
 * 2. Vùng chết xuyên tâm (radial deadzone) không nhảy bậc nhằm triệt rung vi mô khi mặt đứng yên.
 * 3. Làm mượt thích ứng One-Euro Filter (mặc định, Casiez et al. CHI 2012) kèm tuỳ chọn EMA độc lập `dt`.
 * 4. Máy trạng thái mất mặt: giữ hướng nhìn cuối (`holding`) trong `holdDurationMs` rồi trôi mượt về
 *    giữa `(0°, 0°)` (`returning` → `centered`) để tránh giật mắt khi người xem chớp mắt hay rời đi.
 *
 * Lưu ý: Hằng số hình học mặc định là tham số tham chiếu ước lượng (chưa đối chiếu CAD vỏ 0.1 trên
 * `LIVA-assets/cup/`); caller truyền `geometry` thật khi tích hợp sau K74.
 */

export type CupGazeSmoothingMode = 'one-euro' | 'ema';
export type CupGazeState = 'centered' | 'tracking' | 'holding' | 'returning';

export interface CupCameraGeometry {
  /** Góc nhìn ngang của ống kính camera (độ). */
  readonly horizontalFovDeg: number;
  /** Góc nhìn dọc của ống kính camera (độ). */
  readonly verticalFovDeg: number;
  /** Độ cao tâm ống kính camera phía trên tâm mắt avatar trên màn hình (mm, > 0 = đặt trên nắp). */
  readonly cameraVerticalOffsetMm: number;
  /** Độ lệch ngang của camera so với tâm màn hình (mm, > 0 = lệch phải theo người xem). */
  readonly cameraHorizontalOffsetMm: number;
  /** Góc nghiêng chúc xuống của camera trong nắp so với phương ngang (độ, >= 0). */
  readonly cameraPitchDownDeg: number;
  /** Khoảng cách giả định từ cốc tới người xem khi mẫu không có `faceWidth` (mm). */
  readonly assumedViewerDistanceMm: number;
  /** Bề rộng khuôn mặt người lớn tham chiếu dùng để ước lượng khoảng cách (mm). */
  readonly averageFaceWidthMm: number;
  /** Giới hạn khoảng cách tối thiểu khi ước lượng từ `faceWidth` (mm). */
  readonly minDistanceMm: number;
  /** Giới hạn khoảng cách tối đa khi ước lượng từ `faceWidth` (mm). */
  readonly maxDistanceMm: number;
  /**
   * Đảo trục ngang ảnh camera hay không.
   * - `true` (mặc định): camera đặt trong nắp hướng ra ngoài, khung hình thô chưa lật gương.
   * - `false`: khung hình đã được lật gương ngang sẵn trước khi đưa vào bộ lọc.
   */
  readonly invertHorizontal: boolean;
  /** Biên độ xoay ngang tối đa của ánh nhìn avatar (±độ). */
  readonly maxYawDeg: number;
  /** Biên độ ngước lên tối đa của ánh nhìn avatar (+độ). */
  readonly maxPitchUpDeg: number;
  /** Biên độ cúi xuống tối đa của ánh nhìn avatar (giá trị dương, áp thành `-maxPitchDownDeg`). */
  readonly maxPitchDownDeg: number;
}

export interface CupGazeSample {
  readonly isDetected: boolean;
  /** Hoành độ tâm mắt/mặt chuẩn hoá trong [0, 1] (0 = mép trái ảnh, 1 = mép phải ảnh). */
  readonly centerX?: number;
  /** Tung độ tâm mắt/mặt chuẩn hoá trong [0, 1] (0 = mép trên ảnh, 1 = mép dưới ảnh). */
  readonly centerY?: number;
  /** Bề rộng hộp bao khuôn mặt chuẩn hoá theo chiều rộng ảnh (0, 1], tuỳ chọn để bù thị sai theo cự ly. */
  readonly faceWidth?: number;
  /** Độ tin cậy dò mặt trong [0, 1]. Nếu bỏ trống và `isDetected === true` coi như 1. */
  readonly confidence?: number;
}

export interface CupGazeFilterOptions {
  readonly geometry?: Partial<CupCameraGeometry>;
  /** Ngưỡng tin cậy tối thiểu để chấp nhận mẫu mặt (mặc định 0,5). */
  readonly minConfidence?: number;
  /** Bán kính vùng chết chống rung vi mô (độ, mặc định 1,5°). */
  readonly deadzoneDeg?: number;
  /** Chế độ làm mượt: `'one-euro'` (mặc định) hoặc `'ema'`. */
  readonly smoothingMode?: CupGazeSmoothingMode;
  /** Tần số cắt tối thiểu của One-Euro khi đứng yên (Hz, mặc định 0,8 Hz). */
  readonly oneEuroMinCutoffHz?: number;
  /** Hệ số tăng tần số cắt theo tốc độ góc của One-Euro (mặc định 0,04). */
  readonly oneEuroBeta?: number;
  /** Tần số cắt bộ lọc đạo hàm tốc độ của One-Euro (Hz, mặc định 1,0 Hz). */
  readonly oneEuroDerivativeCutoffHz?: number;
  /** Hằng số thời gian cho chế độ EMA độc lập `dt` (giây, mặc định 0,18 s). */
  readonly emaTauSec?: number;
  /** Thời gian giữ hướng nhìn cuối trước khi trôi về giữa khi mất mặt (ms, mặc định 800 ms). */
  readonly holdDurationMs?: number;
  /** Hằng số thời gian trôi mượt về giữa (giây, mặc định 0,6 s). */
  readonly returnTauSec?: number;
  /** Ngưỡng chốt cứng về đúng (0°, 0°) khi đang trôi về giữa (độ, mặc định 0,05°). */
  readonly centerSnapEpsilonDeg?: number;
  /** Trần `dt` mỗi bước cập nhật để chống giật sau khi tab ngủ (giây, mặc định 0,25 s). */
  readonly maxDtSec?: number;
}

export interface CupGazeAngles {
  readonly yawDeg: number;
  readonly pitchDeg: number;
  readonly estimatedDistanceMm: number;
}

export interface CupGazeOutput {
  readonly state: CupGazeState;
  readonly yawDeg: number;
  readonly pitchDeg: number;
  /** Góc ngang chuẩn hoá trong [-1, 1] chia theo `maxYawDeg`. */
  readonly normalizedX: number;
  /** Góc dọc chuẩn hoá trong [-1, 1] chia theo `maxPitchUpDeg` / `maxPitchDownDeg`. */
  readonly normalizedY: number;
  /** Thời gian liên tục không thấy mặt hợp lệ (ms). */
  readonly lostElapsedMs: number;
  /** `true` nếu mẫu gần nhất được chấp nhận là mặt hợp lệ. */
  readonly isFaceActive: boolean;
}

export const DEFAULT_CUP_CAMERA_GEOMETRY: Readonly<CupCameraGeometry> = Object.freeze({
  horizontalFovDeg: 70,
  verticalFovDeg: 55,
  cameraVerticalOffsetMm: 95,
  cameraHorizontalOffsetMm: 0,
  cameraPitchDownDeg: 4,
  assumedViewerDistanceMm: 700,
  averageFaceWidthMm: 145,
  minDistanceMm: 350,
  maxDistanceMm: 2500,
  invertHorizontal: true,
  maxYawDeg: 35,
  maxPitchUpDeg: 25,
  maxPitchDownDeg: 20,
});

export const DEFAULT_CUP_GAZE_FILTER_CONFIG = Object.freeze({
  minConfidence: 0.5,
  deadzoneDeg: 1.5,
  smoothingMode: 'one-euro' as CupGazeSmoothingMode,
  oneEuroMinCutoffHz: 0.8,
  oneEuroBeta: 0.04,
  oneEuroDerivativeCutoffHz: 1.0,
  emaTauSec: 0.18,
  holdDurationMs: 800,
  returnTauSec: 0.6,
  centerSnapEpsilonDeg: 0.05,
  maxDtSec: 0.25,
});

const DEG_TO_RAD = Math.PI / 180;
const RAD_TO_DEG = 180 / Math.PI;
const MIN_DT_SEC = 0.001;

function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.max(min, Math.min(max, value));
}

function positiveOrDefault(value: number | undefined, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : fallback;
}

function nonNegativeOrDefault(value: number | undefined, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : fallback;
}

function finiteOrDefault(value: number | undefined, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback;
}

export function resolveCupCameraGeometry(
  overrides?: Partial<CupCameraGeometry>
): CupCameraGeometry {
  if (!overrides) return DEFAULT_CUP_CAMERA_GEOMETRY;
  const minDistanceMm = positiveOrDefault(
    overrides.minDistanceMm,
    DEFAULT_CUP_CAMERA_GEOMETRY.minDistanceMm
  );
  const rawMaxDist = positiveOrDefault(
    overrides.maxDistanceMm,
    DEFAULT_CUP_CAMERA_GEOMETRY.maxDistanceMm
  );
  const maxDistanceMm = Math.max(minDistanceMm, rawMaxDist);

  return {
    horizontalFovDeg: clamp(
      positiveOrDefault(overrides.horizontalFovDeg, DEFAULT_CUP_CAMERA_GEOMETRY.horizontalFovDeg),
      10,
      170
    ),
    verticalFovDeg: clamp(
      positiveOrDefault(overrides.verticalFovDeg, DEFAULT_CUP_CAMERA_GEOMETRY.verticalFovDeg),
      10,
      170
    ),
    cameraVerticalOffsetMm: finiteOrDefault(
      overrides.cameraVerticalOffsetMm,
      DEFAULT_CUP_CAMERA_GEOMETRY.cameraVerticalOffsetMm
    ),
    cameraHorizontalOffsetMm: finiteOrDefault(
      overrides.cameraHorizontalOffsetMm,
      DEFAULT_CUP_CAMERA_GEOMETRY.cameraHorizontalOffsetMm
    ),
    cameraPitchDownDeg: clamp(
      finiteOrDefault(overrides.cameraPitchDownDeg, DEFAULT_CUP_CAMERA_GEOMETRY.cameraPitchDownDeg),
      -60,
      60
    ),
    assumedViewerDistanceMm: clamp(
      positiveOrDefault(
        overrides.assumedViewerDistanceMm,
        DEFAULT_CUP_CAMERA_GEOMETRY.assumedViewerDistanceMm
      ),
      minDistanceMm,
      maxDistanceMm
    ),
    averageFaceWidthMm: positiveOrDefault(
      overrides.averageFaceWidthMm,
      DEFAULT_CUP_CAMERA_GEOMETRY.averageFaceWidthMm
    ),
    minDistanceMm,
    maxDistanceMm,
    invertHorizontal:
      typeof overrides.invertHorizontal === 'boolean'
        ? overrides.invertHorizontal
        : DEFAULT_CUP_CAMERA_GEOMETRY.invertHorizontal,
    maxYawDeg: clamp(
      positiveOrDefault(overrides.maxYawDeg, DEFAULT_CUP_CAMERA_GEOMETRY.maxYawDeg),
      1,
      85
    ),
    maxPitchUpDeg: clamp(
      positiveOrDefault(overrides.maxPitchUpDeg, DEFAULT_CUP_CAMERA_GEOMETRY.maxPitchUpDeg),
      1,
      85
    ),
    maxPitchDownDeg: clamp(
      positiveOrDefault(overrides.maxPitchDownDeg, DEFAULT_CUP_CAMERA_GEOMETRY.maxPitchDownDeg),
      1,
      85
    ),
  };
}

/**
 * Ước lượng khoảng cách từ cốc tới khuôn mặt người xem (mm) dựa trên bề rộng hộp bao chuẩn hoá.
 * Nếu `faceWidth` không hợp lệ hoặc bị bỏ trống thì dùng `geometry.assumedViewerDistanceMm`.
 */
export function estimateViewerDistanceMm(
  faceWidth: number | undefined,
  geometry: CupCameraGeometry = DEFAULT_CUP_CAMERA_GEOMETRY
): number {
  if (typeof faceWidth !== 'number' || !Number.isFinite(faceWidth) || faceWidth <= 0) {
    return geometry.assumedViewerDistanceMm;
  }
  const halfFovTan = Math.tan((geometry.horizontalFovDeg * 0.5) * DEG_TO_RAD);
  if (!Number.isFinite(halfFovTan) || halfFovTan <= 0) {
    return geometry.assumedViewerDistanceMm;
  }
  const estimated = geometry.averageFaceWidthMm / (2 * faceWidth * halfFovTan);
  return clamp(estimated, geometry.minDistanceMm, geometry.maxDistanceMm);
}

/**
 * Chiếu vị trí tâm mặt chuẩn hoá trong khung hình camera trên nắp sang góc nhìn mục tiêu
 * `(yawDeg, pitchDeg)` tính từ tâm mắt avatar trên màn hình sau gương, có bù thị sai dọc/ngang.
 * Trả `null` nếu mẫu không có mặt hợp lệ.
 */
export function projectFaceToGazeAngles(
  sample: CupGazeSample,
  geometry: CupCameraGeometry = DEFAULT_CUP_CAMERA_GEOMETRY,
  minConfidence: number = DEFAULT_CUP_GAZE_FILTER_CONFIG.minConfidence
): CupGazeAngles | null {
  if (!sample.isDetected) return null;

  const confidence = sample.confidence === undefined ? 1 : sample.confidence;
  if (!Number.isFinite(confidence) || confidence < minConfidence) return null;

  if (
    typeof sample.centerX !== 'number' ||
    !Number.isFinite(sample.centerX) ||
    typeof sample.centerY !== 'number' ||
    !Number.isFinite(sample.centerY)
  ) {
    return null;
  }

  const cx = clamp(sample.centerX, 0, 1);
  const cy = clamp(sample.centerY, 0, 1);
  const distanceMm = estimateViewerDistanceMm(sample.faceWidth, geometry);

  // Trục ngang: u dương ứng với hướng sang phải theo góc nhìn của người xem.
  const u = (cx - 0.5) * (geometry.invertHorizontal ? -1 : 1);
  const tanHalfH = Math.tan((geometry.horizontalFovDeg * 0.5) * DEG_TO_RAD);
  const camYawRad = Math.atan(2 * u * tanHalfH);
  const viewerX = geometry.cameraHorizontalOffsetMm + distanceMm * Math.tan(camYawRad);
  const rawYawDeg = Math.atan2(viewerX, distanceMm) * RAD_TO_DEG;

  // Trục dọc: ảnh có y tăng xuống dưới nên đảo dấu (0.5 - cy), trừ góc chúc xuống của camera,
  // rồi cộng độ lệch chiều cao nắp–màn hình để khử thị sai dọc.
  const tanHalfV = Math.tan((geometry.verticalFovDeg * 0.5) * DEG_TO_RAD);
  const camPitchRad = Math.atan(2 * (0.5 - cy) * tanHalfV) - geometry.cameraPitchDownDeg * DEG_TO_RAD;
  const viewerY = geometry.cameraVerticalOffsetMm + distanceMm * Math.tan(camPitchRad);
  const rawPitchDeg = Math.atan2(viewerY, distanceMm) * RAD_TO_DEG;

  return {
    yawDeg: clamp(rawYawDeg, -geometry.maxYawDeg, geometry.maxYawDeg),
    pitchDeg: clamp(rawPitchDeg, -geometry.maxPitchDownDeg, geometry.maxPitchUpDeg),
    estimatedDistanceMm: distanceMm,
  };
}

/**
 * Vùng chết xuyên tâm (radial deadzone) không nhảy bậc:
 * - Trong bán kính `deadzoneDeg` quanh điểm neo `(anchorYaw, anchorPitch)`: giữ nguyên điểm neo.
 * - Ngoài bán kính: trượt mượt điểm neo về phía đầu vào một lượng `(dist - deadzoneDeg)`.
 */
export function applyRadialDeadzone(
  rawYawDeg: number,
  rawPitchDeg: number,
  anchorYawDeg: number,
  anchorPitchDeg: number,
  deadzoneDeg: number
): { yawDeg: number; pitchDeg: number } {
  if (!Number.isFinite(deadzoneDeg) || deadzoneDeg <= 0) {
    return { yawDeg: rawYawDeg, pitchDeg: rawPitchDeg };
  }
  const dx = rawYawDeg - anchorYawDeg;
  const dy = rawPitchDeg - anchorPitchDeg;
  const dist = Math.hypot(dx, dy);
  if (dist <= deadzoneDeg || dist === 0) {
    return { yawDeg: anchorYawDeg, pitchDeg: anchorPitchDeg };
  }
  const scale = (dist - deadzoneDeg) / dist;
  return {
    yawDeg: anchorYawDeg + dx * scale,
    pitchDeg: anchorPitchDeg + dy * scale,
  };
}

/** Hệ số lọc thông thấp bậc 1 của One-Euro Filter theo tần số cắt `cutoffHz` và bước thời gian `dtSec`. */
export function computeOneEuroAlpha(cutoffHz: number, dtSec: number): number {
  const safeCutoff = Math.max(1e-4, cutoffHz);
  const safeDt = Math.max(MIN_DT_SEC, dtSec);
  const tau = 1 / (2 * Math.PI * safeCutoff);
  return 1 / (1 + tau / safeDt);
}

/** Hệ số EMA độc lập tốc độ khung hình: `1 - exp(-dtSec / tauSec)`. */
export function computeEmaAlpha(tauSec: number, dtSec: number): number {
  if (!Number.isFinite(tauSec) || tauSec <= 0) return 1;
  const safeDt = Math.max(MIN_DT_SEC, dtSec);
  return 1 - Math.exp(-safeDt / tauSec);
}

interface OneEuroAxisState {
  filteredDeriv: number;
  prevInput: number | null;
}

/**
 * Bộ lọc góc nhìn người xem cho màn Cốc Lyra (N43).
 *
 * Luồng mỗi khung dò mặt:
 * `CupGazeSample` → chiếu hình học có bù thị sai nắp → vùng chết xuyên tâm → One-Euro / EMA
 * → máy trạng thái mất mặt (`holding` rồi `returning` về `(0°, 0°)`).
 */
export class CupGazeFilter {
  private readonly geometry: CupCameraGeometry;
  private readonly minConfidence: number;
  private readonly deadzoneDeg: number;
  private readonly smoothingMode: CupGazeSmoothingMode;
  private readonly oneEuroMinCutoffHz: number;
  private readonly oneEuroBeta: number;
  private readonly oneEuroDerivativeCutoffHz: number;
  private readonly emaTauSec: number;
  private readonly holdDurationMs: number;
  private readonly returnTauSec: number;
  private readonly centerSnapEpsilonDeg: number;
  private readonly maxDtSec: number;

  private state: CupGazeState = 'centered';
  private yawDeg = 0;
  private pitchDeg = 0;
  private anchorYawDeg = 0;
  private anchorPitchDeg = 0;
  private lostElapsedMs = 0;
  private isFaceActive = false;
  private lastTimestampMs: number | null = null;

  private yawDerivState: OneEuroAxisState = { filteredDeriv: 0, prevInput: null };
  private pitchDerivState: OneEuroAxisState = { filteredDeriv: 0, prevInput: null };

  constructor(options: CupGazeFilterOptions = {}) {
    this.geometry = resolveCupCameraGeometry(options.geometry);
    this.minConfidence = clamp(
      nonNegativeOrDefault(options.minConfidence, DEFAULT_CUP_GAZE_FILTER_CONFIG.minConfidence),
      0,
      1
    );
    this.deadzoneDeg = nonNegativeOrDefault(
      options.deadzoneDeg,
      DEFAULT_CUP_GAZE_FILTER_CONFIG.deadzoneDeg
    );
    this.smoothingMode =
      options.smoothingMode === 'ema' ? 'ema' : DEFAULT_CUP_GAZE_FILTER_CONFIG.smoothingMode;
    this.oneEuroMinCutoffHz = positiveOrDefault(
      options.oneEuroMinCutoffHz,
      DEFAULT_CUP_GAZE_FILTER_CONFIG.oneEuroMinCutoffHz
    );
    this.oneEuroBeta = nonNegativeOrDefault(
      options.oneEuroBeta,
      DEFAULT_CUP_GAZE_FILTER_CONFIG.oneEuroBeta
    );
    this.oneEuroDerivativeCutoffHz = positiveOrDefault(
      options.oneEuroDerivativeCutoffHz,
      DEFAULT_CUP_GAZE_FILTER_CONFIG.oneEuroDerivativeCutoffHz
    );
    this.emaTauSec = positiveOrDefault(options.emaTauSec, DEFAULT_CUP_GAZE_FILTER_CONFIG.emaTauSec);
    this.holdDurationMs = nonNegativeOrDefault(
      options.holdDurationMs,
      DEFAULT_CUP_GAZE_FILTER_CONFIG.holdDurationMs
    );
    this.returnTauSec = positiveOrDefault(
      options.returnTauSec,
      DEFAULT_CUP_GAZE_FILTER_CONFIG.returnTauSec
    );
    this.centerSnapEpsilonDeg = nonNegativeOrDefault(
      options.centerSnapEpsilonDeg,
      DEFAULT_CUP_GAZE_FILTER_CONFIG.centerSnapEpsilonDeg
    );
    this.maxDtSec = positiveOrDefault(options.maxDtSec, DEFAULT_CUP_GAZE_FILTER_CONFIG.maxDtSec);
  }

  private smoothAxis(
    current: number,
    target: number,
    dtSec: number,
    derivState: OneEuroAxisState
  ): number {
    if (this.smoothingMode === 'ema') {
      const alpha = computeEmaAlpha(this.emaTauSec, dtSec);
      return current + alpha * (target - current);
    }

    // One-Euro Filter: ước lượng đạo hàm tốc độ để tăng tần số cắt khi mặt di chuyển nhanh.
    const rawDeriv =
      derivState.prevInput === null ? 0 : (target - derivState.prevInput) / dtSec;
    derivState.prevInput = target;
    const derivAlpha = computeOneEuroAlpha(this.oneEuroDerivativeCutoffHz, dtSec);
    derivState.filteredDeriv += derivAlpha * (rawDeriv - derivState.filteredDeriv);

    const adaptiveCutoff =
      this.oneEuroMinCutoffHz + this.oneEuroBeta * Math.abs(derivState.filteredDeriv);
    const alpha = computeOneEuroAlpha(adaptiveCutoff, dtSec);
    return current + alpha * (target - current);
  }

  private buildOutput(): CupGazeOutput {
    const clampedYaw = clamp(this.yawDeg, -this.geometry.maxYawDeg, this.geometry.maxYawDeg);
    const clampedPitch = clamp(
      this.pitchDeg,
      -this.geometry.maxPitchDownDeg,
      this.geometry.maxPitchUpDeg
    );
    const normalizedX = clamp(clampedYaw / this.geometry.maxYawDeg, -1, 1);
    const normalizedY =
      clampedPitch >= 0
        ? clamp(clampedPitch / this.geometry.maxPitchUpDeg, 0, 1)
        : clamp(clampedPitch / this.geometry.maxPitchDownDeg, -1, 0);

    return {
      state: this.state,
      yawDeg: clampedYaw,
      pitchDeg: clampedPitch,
      normalizedX,
      normalizedY,
      lostElapsedMs: this.lostElapsedMs,
      isFaceActive: this.isFaceActive,
    };
  }

  /** Cập nhật bộ lọc bằng mẫu dò mặt mới tại mốc thời gian `timestampMs` (đơn điệu, ms). */
  update(sample: CupGazeSample, timestampMs: number): CupGazeOutput {
    const safeTs = Number.isFinite(timestampMs)
      ? timestampMs
      : (this.lastTimestampMs ?? 0) + 125;

    let rawDeltaMs = 0;
    if (this.lastTimestampMs !== null) {
      rawDeltaMs = Math.max(0, safeTs - this.lastTimestampMs);
    }
    this.lastTimestampMs = safeTs;

    const dtSec = clamp(rawDeltaMs > 0 ? rawDeltaMs / 1000 : 1 / 8, MIN_DT_SEC, this.maxDtSec);
    const projected = projectFaceToGazeAngles(sample, this.geometry, this.minConfidence);

    if (projected !== null) {
      this.isFaceActive = true;
      this.lostElapsedMs = 0;

      // Nếu mới quay lại từ trạng thái trôi/giữa, đặt điểm neo vùng chết tại góc hiện tại.
      if (this.state !== 'tracking' && this.state !== 'holding') {
        this.anchorYawDeg = this.yawDeg;
        this.anchorPitchDeg = this.pitchDeg;
        this.yawDerivState = { filteredDeriv: 0, prevInput: this.yawDeg };
        this.pitchDerivState = { filteredDeriv: 0, prevInput: this.pitchDeg };
      }

      const deadzoned = applyRadialDeadzone(
        projected.yawDeg,
        projected.pitchDeg,
        this.anchorYawDeg,
        this.anchorPitchDeg,
        this.deadzoneDeg
      );
      this.anchorYawDeg = deadzoned.yawDeg;
      this.anchorPitchDeg = deadzoned.pitchDeg;

      this.yawDeg = clamp(
        this.smoothAxis(this.yawDeg, deadzoned.yawDeg, dtSec, this.yawDerivState),
        -this.geometry.maxYawDeg,
        this.geometry.maxYawDeg
      );
      this.pitchDeg = clamp(
        this.smoothAxis(this.pitchDeg, deadzoned.pitchDeg, dtSec, this.pitchDerivState),
        -this.geometry.maxPitchDownDeg,
        this.geometry.maxPitchUpDeg
      );
      this.state = 'tracking';
      return this.buildOutput();
    }

    // Không thấy mặt hợp lệ.
    this.isFaceActive = false;

    if (this.state === 'centered') {
      this.lostElapsedMs += rawDeltaMs;
      return this.buildOutput();
    }

    this.lostElapsedMs += rawDeltaMs;

    if (this.lostElapsedMs <= this.holdDurationMs) {
      this.state = 'holding';
      return this.buildOutput();
    }

    // Quá thời gian giữ: trôi mượt theo hàm mũ về gốc (0°, 0°).
    const returnDtSec =
      this.state === 'holding'
        ? clamp((this.lostElapsedMs - this.holdDurationMs) / 1000, MIN_DT_SEC, this.maxDtSec)
        : dtSec;
    const decay = Math.exp(-returnDtSec / this.returnTauSec);
    this.yawDeg *= decay;
    this.pitchDeg *= decay;
    this.anchorYawDeg = this.yawDeg;
    this.anchorPitchDeg = this.pitchDeg;
    this.yawDerivState = { filteredDeriv: 0, prevInput: this.yawDeg };
    this.pitchDerivState = { filteredDeriv: 0, prevInput: this.pitchDeg };

    if (Math.hypot(this.yawDeg, this.pitchDeg) <= this.centerSnapEpsilonDeg) {
      this.yawDeg = 0;
      this.pitchDeg = 0;
      this.anchorYawDeg = 0;
      this.anchorPitchDeg = 0;
      this.state = 'centered';
    } else {
      this.state = 'returning';
    }

    return this.buildOutput();
  }

  getOutput(): CupGazeOutput {
    return this.buildOutput();
  }

  reset(): void {
    this.state = 'centered';
    this.yawDeg = 0;
    this.pitchDeg = 0;
    this.anchorYawDeg = 0;
    this.anchorPitchDeg = 0;
    this.lostElapsedMs = 0;
    this.isFaceActive = false;
    this.lastTimestampMs = null;
    this.yawDerivState = { filteredDeriv: 0, prevInput: null };
    this.pitchDerivState = { filteredDeriv: 0, prevInput: null };
  }
}
