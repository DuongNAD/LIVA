/**
 * cupOffAxisParallax.ts — Thị sai lệch trục & điều khiển ánh nhìn Lyra cho Cốc (N43 / BL-08) — Rev 6.2.1
 *
 * Thuần TypeScript, 0 phụ thuộc runtime. Ma trận chiếu 4x4 column-major dùng trực tiếp với
 * `THREE.Matrix4.fromArray()`.
 *
 * Hệ toạ độ màn hình (đơn vị mm):
 *  - Gốc (0, 0, 0): tâm tấm nền DFR1262 AMOLED (cao độ tuyệt đối Z = 203,0 mm trên bản vẽ).
 *  - +X: sang phải người xem.  +Y: lên trên.  +Z: ra phía trước, về phía người xem (mặt màn tại z = 0).
 *
 * Luồng dữ liệu (một nguồn sự thật duy nhất):
 *   khung camera → dò mặt (bất kỳ bộ dò nào) → `faceObservationFromNormalized()` (góc THÔ trong hệ camera)
 *   → controller: chọn người (DoA / giữ mục tiêu / gần nhất) → vị trí mắt 3D → One-Euro 3D theo dấu thời
 *   gian khung camera → ngoại suy tới thời điểm vẽ → (a) ma trận chiếu lệch trục, (b) xoay đầu + dịch UV mắt.
 *
 * Sửa so với Rev 6.2:
 *  1. Ma trận chiếu dựng bằng ĐƠN VỊ CẢNH (mm × sceneUnitsPerMm). Bản 6.2 dựng near/far bằng mm trong khi
 *     đặt camera bằng mét → mọi vật bị cắt khỏi khối nhìn (NDC z ≈ −62, màn trống).
 *  2. Chọn người diễn ra TRƯỚC khi lọc, bộ lọc nằm trong controller → ánh nhìn và thị sai luôn theo đúng
 *     `activeFaceId` (bản 6.2: DoA chỉ đổi nhãn, Lyra vẫn nhìn người khác).
 *  3. Vận tốc lấy từ bộ lọc theo dấu thời gian khung camera, vị trí ngoại suy liên tục theo thời gian vẽ →
 *     hết rung 0/15/0/15 mm khi camera dò 10–15 Hz còn màn vẽ 25 Hz.
 *  4. DoA chỉ dùng khi người dùng đang nói và Lyra KHÔNG nói (tránh khoá vào loa của chính cốc), có hiệu
 *     chỉnh gốc 0° và chiều quay của mảng mic.
 *  5. Có trễ chuyển mục tiêu (chống nhảy qua lại giữa 2 người) và ghép lại mục tiêu theo vị trí khi bộ dò đổi id.
 *  6. Mặt ở xa (> multiViewerMaxDistanceMm) không tính là người xem thứ hai.
 *  7. Hợp đồng đầu vào là quan sát THÔ trong hệ camera. KHÔNG đưa đầu ra của `cupGazeFilter.ts` vào đây:
 *     góc của nó đã tính từ mắt avatar (đã bù lệch camera), đã kẹp biên và có vùng chết → bù lệch hai lần.
 *
 * Tích hợp Three.js (gợi ý):
 *   - Đặt Lyra trong "hệ màn hình" với kích thước vật lý thu nhỏ (ví dụ cao ~0,15 m nếu 1 unit = 1 m),
 *     đứng sau mặt kính (z < 0), chân chạm mép dưới màn (y = −H/2).
 *   - camera.position.set(out.cameraPositionScene.x, .y, .z); camera.quaternion.identity();
 *   - camera.projectionMatrix.fromArray(out.projectionMatrix); camera.projectionMatrixInverse.copy(camera.projectionMatrix).invert();
 *   - KHÔNG gọi camera.updateProjectionMatrix() sau đó (sẽ ghi đè ma trận lệch trục).
 */

export interface Vec3Mm {
  readonly x: number;
  readonly y: number;
  readonly z: number;
}

export interface CupScreenGeometryMm {
  /** Chiều rộng vùng hiển thị (mm). DFR1262 = 74,46 */
  readonly widthMm: number;
  /** Chiều cao vùng hiển thị (mm). DFR1262 = 162,56 */
  readonly heightMm: number;
  /** Cao độ tuyệt đối mép dưới màn so với đáy đế (mm). Rev 6.2 = 121,7 */
  readonly bottomAbsZMm: number;
  /** Vị trí mắt Lyra tính từ đáy màn [0..1]. Mặc định 0,74 (~242 mm) — phụ thuộc khung hình cảnh */
  readonly lyraEyeHeightRatio: number;
}

export interface CupCameraMountConfig {
  /** Lệch ngang tâm ống kính so với tâm màn (mm). */
  readonly offsetXMm: number;
  /** Cao độ tâm ống kính so với tâm màn (mm). Rev 6.2 = +108,0 */
  readonly offsetYMm: number;
  /** Khoảng nhô ra trước của ống kính so với mặt phẳng màn (mm). Rev 6.2 = +62,8 */
  readonly forwardZMm: number;
  /** Góc ngước lên (+) / chúc xuống (−) của camera (độ). Rev 6.2 = +8,0 */
  readonly tiltUpDeg: number;
  /** Trường nhìn ngang/dọc SAU khi đã khử méo ống kính (độ). Cam 3 Wide ≈ 102 × 67, Standard ≈ 66 × 41 */
  readonly hFovDeg: number;
  readonly vFovDeg: number;
  /** `true` nếu khung hình thô chưa lật gương (camera nhìn ra ngoài về phía người xem). */
  readonly invertHorizontal: boolean;
}

export interface CupMicArrayConfig {
  /** Tâm mảng mic XVF3800 nằm trước mặt màn bao nhiêu mm (trục cốc). Rev 6.2 ≈ +6,8 */
  readonly forwardZMm: number;
  /** Hiệu chỉnh gốc 0° của DoA sao cho 0° = chính diện cốc (đo khi lắp). */
  readonly doaZeroOffsetDeg: number;
  /** +1 nếu DoA tăng khi người nói sang phải người xem, −1 nếu ngược lại (đo khi lắp). */
  readonly doaSign: 1 | -1;
}

export interface CupOffAxisConfig {
  readonly screen: CupScreenGeometryMm;
  readonly camera: CupCameraMountConfig;
  readonly micArray: CupMicArrayConfig;
  /** Vị trí mắt mặc định khi không có người / tắt thị sai (mm). */
  readonly defaultViewerZMm: number;
  readonly minViewerZMm: number;
  readonly maxViewerZMm: number;
  readonly maxEyeOffsetXMm: number;
  readonly maxEyeOffsetYMm: number;
  /** Biên độ thị sai [0..1]: 0 = chiếu đối xứng, 1 = đúng vật lý. */
  readonly parallaxStrength: number;
  /** Bù trễ xử lý/hiển thị cộng thêm khi ngoại suy (ms). */
  readonly latencyLeadMs: number;
  /** Tổng thời gian ngoại suy tối đa kể từ khung camera cuối (ms). */
  readonly maxPredictionMs: number;
  /** Trần độ dịch do ngoại suy (mm, theo độ dài vector). */
  readonly maxLeadDisplacementMm: number;
  /** Hằng số thời gian trộn trọng số thị sai / trôi về mặc định (ms). */
  readonly blendTauMs: number;
  /** One-Euro 3D (đơn vị mm, mm/s). */
  readonly oneEuroMinCutoffHz: number;
  readonly oneEuroBeta: number;
  readonly oneEuroDerivativeCutoffHz: number;
  /** Giữ mục tiêu bao lâu sau lần thấy cuối trước khi coi là mất mặt (ms). */
  readonly lostHoldMs: number;
  /** Người mới phải được ưu tiên liên tục bao lâu mới chuyển mục tiêu (ms). */
  readonly targetSwitchHoldMs: number;
  /** Ghép lại mục tiêu theo vị trí khi bộ dò đổi id (mm). */
  readonly reassociateRadiusMm: number;
  /** Chỉ mặt gần hơn ngưỡng này mới tính là người xem (mm). */
  readonly multiViewerMaxDistanceMm: number;
  readonly doaMatchToleranceDeg: number;
  /** Bề rộng mặt người lớn tham chiếu để ước lượng khoảng cách (mm). */
  readonly averageFaceWidthMm: number;
  readonly assumedViewerDistanceMm: number;
  readonly nearMm: number;
  readonly farMm: number;
  /** Đổi mm sang đơn vị Three.js (0,001 nếu 1 unit = 1 m). */
  readonly sceneUnitsPerMm: number;
}

/** Một khuôn mặt trong hệ CAMERA (góc thô, chưa kẹp, chưa vùng chết). */
export interface FaceObservation {
  readonly id: string;
  /** Góc ngang so với trục quang (rad, + = người xem lệch sang phải). */
  readonly yawRad: number;
  /** Góc dọc so với trục quang (rad, + = cao hơn trục quang). */
  readonly pitchRad: number;
  /** Khoảng cách từ ống kính tới mắt người xem (mm). */
  readonly distanceMm: number;
}

/** Kết quả một lần dò mặt MỚI (có thể 0 mặt). */
export interface FaceDetectionFrame {
  /** Thời điểm chụp khung camera, cùng đồng hồ với `nowMs` (ms). */
  readonly timestampMs: number;
  readonly faces: readonly FaceObservation[];
}

export interface DoaReading {
  /** Góc phương vị thô từ XVF3800 (độ). */
  readonly azimuthDeg: number;
  /** VAD phía người dùng: chỉ tin DoA khi đang có người nói. */
  readonly userSpeaking: boolean;
}

export interface CupPrivacyGateState {
  /** Đồng ý dùng camera cục bộ (fail-closed như U20). */
  readonly consentGranted: boolean;
  /** Nắp che cơ học đang đóng (đọc từ công tắc hành trình hoặc khung hình tối). */
  readonly shutterClosed: boolean;
}

export interface CupParallaxFrameInput {
  /** Thời điểm vẽ khung hình hiện tại (ms, cùng đồng hồ với `timestampMs`). */
  readonly nowMs: number;
  readonly privacy: CupPrivacyGateState;
  /** Chỉ truyền khi có kết quả dò MỚI; khung vẽ không có kết quả mới thì bỏ trống. */
  readonly detection?: FaceDetectionFrame | null;
  readonly doa?: DoaReading | null;
  /** Lyra đang phát tiếng (bỏ qua DoA để không khoá vào loa của cốc). */
  readonly lyraSpeaking?: boolean;
  readonly parallaxEnabled?: boolean;
}

export interface GazeRigOutput {
  /** Xoay cổ/đầu quanh trục Y (rad, + = hướng về phía phải của người xem). */
  readonly headYawRad: number;
  /** Ngẩng/cúi đầu (rad, + = nhìn lên). */
  readonly headPitchRad: number;
  /** Dịch UV texture mắt (mô hình không có xương mắt — mục M3). Cần hiệu chỉnh theo atlas mắt. */
  readonly eyeTextureOffsetU: number;
  readonly eyeTextureOffsetV: number;
}

export type CupParallaxSuppressionReason =
  | 'none'
  | 'privacy_blocked'
  | 'disabled_by_user'
  | 'multi_viewer'
  | 'no_face';

export interface CupParallaxFrameOutput {
  /** Mắt hiệu dụng cho ma trận chiếu (mm), đã ngoại suy và trộn theo trọng số. */
  readonly effectiveEyeMm: Vec3Mm;
  /** Mắt đã lọc (không ngoại suy) dùng cho ánh nhìn (mm). */
  readonly gazeEyeMm: Vec3Mm;
  /** Vị trí camera Three.js (đơn vị cảnh). */
  readonly cameraPositionScene: Vec3Mm;
  /** Ma trận chiếu lệch trục 4x4 column-major, ĐƠN VỊ CẢNH. */
  readonly projectionMatrix: readonly number[];
  readonly parallaxWeight: number;
  readonly gazeRig: GazeRigOutput;
  readonly activeFaceId: string | null;
  /** Camera đang được phép chạy (hiện chỉ báo trên cup.html). */
  readonly cameraIndicatorActive: boolean;
  readonly parallaxSuppressionReason: CupParallaxSuppressionReason;
}

export const REV_6_2_SCREEN_GEOMETRY: CupScreenGeometryMm = {
  widthMm: 74.46,
  heightMm: 162.56,
  bottomAbsZMm: 121.7,
  lyraEyeHeightRatio: 0.74,
};

export const REV_6_2_CAMERA_MOUNT: CupCameraMountConfig = {
  offsetXMm: 0.0,
  offsetYMm: 108.0, // Z_cam 311,0 − Z_tâm_màn 203,0
  forwardZMm: 62.8, // mặt màn +6,8 − ống kính −56,0
  tiltUpDeg: 8.0,
  hFovDeg: 102.0,
  vFovDeg: 67.0,
  invertHorizontal: true,
};

export const REV_6_2_MIC_ARRAY: CupMicArrayConfig = {
  forwardZMm: 6.8,
  doaZeroOffsetDeg: 0.0,
  doaSign: 1,
};

export const DEFAULT_CUP_OFF_AXIS_CONFIG: CupOffAxisConfig = {
  screen: REV_6_2_SCREEN_GEOMETRY,
  camera: REV_6_2_CAMERA_MOUNT,
  micArray: REV_6_2_MIC_ARRAY,
  defaultViewerZMm: 600.0,
  minViewerZMm: 280.0,
  maxViewerZMm: 1600.0,
  maxEyeOffsetXMm: 350.0,
  maxEyeOffsetYMm: 260.0,
  parallaxStrength: 0.65,
  latencyLeadMs: 50.0,
  maxPredictionMs: 150.0,
  maxLeadDisplacementMm: 25.0,
  blendTauMs: 250.0,
  oneEuroMinCutoffHz: 1.0,
  oneEuroBeta: 0.015,
  oneEuroDerivativeCutoffHz: 1.0,
  lostHoldMs: 800.0,
  targetSwitchHoldMs: 400.0,
  reassociateRadiusMm: 150.0,
  multiViewerMaxDistanceMm: 1500.0,
  doaMatchToleranceDeg: 18.0,
  averageFaceWidthMm: 145.0,
  assumedViewerDistanceMm: 650.0,
  nearMm: 20.0,
  farMm: 3000.0,
  sceneUnitsPerMm: 0.001,
};

const DEG_TO_RAD = Math.PI / 180.0;
const RAD_TO_DEG = 180.0 / Math.PI;
const ZERO_RIG: GazeRigOutput = { headYawRad: 0, headPitchRad: 0, eyeTextureOffsetU: 0, eyeTextureOffsetV: 0 };

export function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return value < min ? min : value > max ? max : value;
}

function isFiniteVec(v: Vec3Mm): boolean {
  return Number.isFinite(v.x) && Number.isFinite(v.y) && Number.isFinite(v.z);
}

function lerpVec(a: Vec3Mm, b: Vec3Mm, t: number): Vec3Mm {
  return { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t, z: a.z + (b.z - a.z) * t };
}

function dist3(a: Vec3Mm, b: Vec3Mm): number {
  return Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
}

/** Khoảng cách đứng từ tâm ống kính camera tới mắt Lyra trên màn (mm). */
export function computeCameraToLyraEyeOffsetMm(
  screen: CupScreenGeometryMm,
  camera: CupCameraMountConfig,
): number {
  const screenCenterZ = screen.bottomAbsZMm + screen.heightMm * 0.5;
  const lyraEyeZ = screen.bottomAbsZMm + screen.heightMm * clamp(screen.lyraEyeHeightRatio, 0, 1);
  return screenCenterZ + camera.offsetYMm - lyraEyeZ;
}

/**
 * Đổi hộp mặt chuẩn hoá từ bộ dò (ảnh ĐÃ khử méo) sang quan sát thô trong hệ camera theo mô hình pinhole.
 * centerX/centerY ∈ [0, 1] (0 = trái/trên ảnh), faceWidth = bề rộng hộp mặt / bề rộng ảnh.
 */
export function faceObservationFromNormalized(
  input: { readonly id: string; readonly centerX: number; readonly centerY: number; readonly faceWidth?: number },
  mount: CupCameraMountConfig = REV_6_2_CAMERA_MOUNT,
  averageFaceWidthMm: number = DEFAULT_CUP_OFF_AXIS_CONFIG.averageFaceWidthMm,
  assumedDistanceMm: number = DEFAULT_CUP_OFF_AXIS_CONFIG.assumedViewerDistanceMm,
): FaceObservation {
  const tanH = Math.tan(mount.hFovDeg * 0.5 * DEG_TO_RAD);
  const tanV = Math.tan(mount.vFovDeg * 0.5 * DEG_TO_RAD);
  const u = (clamp(input.centerX, 0, 1) - 0.5) * (mount.invertHorizontal ? -1 : 1);
  const v = 0.5 - clamp(input.centerY, 0, 1);
  const tx = 2 * u * tanH; // x/z trên mặt phẳng ảnh chuẩn hoá
  const ty = 2 * v * tanV; // y/z
  const fw = input.faceWidth;
  const depthMm =
    typeof fw === 'number' && Number.isFinite(fw) && fw > 0
      ? averageFaceWidthMm / (2 * fw * tanH)
      : assumedDistanceMm / Math.sqrt(1 + tx * tx + ty * ty);
  return {
    id: input.id,
    yawRad: Math.atan(tx),
    // Góc dọc kiểu cầu, khớp với gazeAnglesToViewerEye3D: tan(pitch) = ty / sqrt(1 + tx²)
    pitchRad: Math.atan2(ty, Math.sqrt(1 + tx * tx)),
    distanceMm: depthMm * Math.sqrt(1 + tx * tx + ty * ty),
  };
}

/** Quan sát thô (hệ camera) → vị trí mắt người xem trong hệ màn hình (mm). */
export function gazeAnglesToViewerEye3D(
  sample: { readonly yawRad: number; readonly pitchRad: number; readonly distanceMm: number },
  mount: CupCameraMountConfig = REV_6_2_CAMERA_MOUNT,
): Vec3Mm {
  const dist = Math.max(1.0, Number.isFinite(sample.distanceMm) ? sample.distanceMm : 600.0);
  const cosPitch = Math.cos(sample.pitchRad);
  const camX = dist * cosPitch * Math.sin(sample.yawRad);
  const camY = dist * Math.sin(sample.pitchRad);
  const camZ = dist * cosPitch * Math.cos(sample.yawRad);
  // Camera ngước lên θ: trục quang (0,0,1)_cam = (0, sinθ, cosθ)_màn ; trục trên (0,1,0)_cam = (0, cosθ, −sinθ)_màn
  const t = mount.tiltUpDeg * DEG_TO_RAD;
  const cupY = camY * Math.cos(t) + camZ * Math.sin(t);
  const cupZ = -camY * Math.sin(t) + camZ * Math.cos(t);
  return { x: mount.offsetXMm + camX, y: mount.offsetYMm + cupY, z: mount.forwardZMm + cupZ };
}

/** Phương vị của một vị trí mắt nhìn từ tâm mảng mic (độ, 0 = chính diện, + = phải người xem). */
export function azimuthFromMicArrayDeg(eyeMm: Vec3Mm, mic: CupMicArrayConfig = REV_6_2_MIC_ARRAY): number {
  return Math.atan2(eyeMm.x, eyeMm.z - mic.forwardZMm) * RAD_TO_DEG;
}

/**
 * Ma trận chiếu lệch trục (Kooima 2009, màn song song mặt XY), column-major, NDC z ∈ [−1, 1].
 * MỌI tham số phải cùng một đơn vị độ dài (đơn vị cảnh). Bốn góc màn luôn ánh xạ đúng NDC ±1.
 */
export function buildOffAxisProjectionMatrix(
  eye: Vec3Mm,
  screenWidth: number,
  screenHeight: number,
  near: number,
  far: number,
): number[] {
  const ez = Math.max(near * 1.05, eye.z);
  const halfW = screenWidth * 0.5;
  const halfH = screenHeight * 0.5;
  const k = near / ez;
  const left = (-halfW - eye.x) * k;
  const right = (halfW - eye.x) * k;
  const bottom = (-halfH - eye.y) * k;
  const top = (halfH - eye.y) * k;

  const m = new Array<number>(16).fill(0);
  m[0] = (2 * near) / (right - left);
  m[5] = (2 * near) / (top - bottom);
  m[8] = (right + left) / (right - left);
  m[9] = (top + bottom) / (top - bottom);
  m[10] = -(far + near) / (far - near);
  m[11] = -1;
  m[14] = (-2 * far * near) / (far - near);
  return m;
}

/** Xoay đầu + dịch UV mắt để Lyra nhìn về vị trí mắt người xem (hệ màn hình, mm). */
export function computeGazeRigFromEye(
  eyeMm: Vec3Mm,
  screen: CupScreenGeometryMm,
  maxHeadYawRad = 28 * DEG_TO_RAD,
  maxHeadPitchRad = 18 * DEG_TO_RAD,
  maxEyeUvShift = 0.08,
): GazeRigOutput {
  const lyraEyeY = (clamp(screen.lyraEyeHeightRatio, 0, 1) - 0.5) * screen.heightMm;
  const dx = eyeMm.x;
  const dy = eyeMm.y - lyraEyeY;
  const dz = Math.max(50.0, eyeMm.z);
  const rawYaw = Math.atan2(dx, dz);
  const rawPitch = Math.atan2(dy, Math.hypot(dx, dz));
  const headYawRad = clamp(rawYaw * 0.7, -maxHeadYawRad, maxHeadYawRad);
  const headPitchRad = clamp(rawPitch * 0.65, -maxHeadPitchRad, maxHeadPitchRad);
  return {
    headYawRad,
    headPitchRad,
    eyeTextureOffsetU: clamp((rawYaw - headYawRad) * 0.25, -maxEyeUvShift, maxEyeUvShift),
    eyeTextureOffsetV: clamp((rawPitch - headPitchRad) * 0.22, -maxEyeUvShift, maxEyeUvShift),
  };
}

function oneEuroAlpha(cutoffHz: number, dtSec: number): number {
  const tau = 1 / (2 * Math.PI * Math.max(1e-6, cutoffHz));
  return 1 / (1 + tau / dtSec);
}

/**
 * One-Euro 1 chiều. Vận tốc lấy từ hiệu hai mẫu THÔ liên tiếp rồi lọc thông thấp: không bị cộng dồn độ trễ
 * của vị trí đã lọc (cách lấy từ giá trị đã lọc làm vận tốc dư ~75% khi đầu di chuyển đều → ngoại suy rung).
 */
class OneEuro1D {
  private x: number | null = null;
  private prevRaw: number | null = null;
  private dx = 0;
  private readonly minCutoffHz: number;
  private readonly beta: number;
  private readonly dCutoffHz: number;

  constructor(minCutoffHz: number, beta: number, dCutoffHz: number) {
    this.minCutoffHz = minCutoffHz;
    this.beta = beta;
    this.dCutoffHz = dCutoffHz;
  }

  reset(): void {
    this.x = null;
    this.prevRaw = null;
    this.dx = 0;
  }

  resetVelocity(): void {
    this.dx = 0;
    this.prevRaw = null;
  }

  get value(): number | null {
    return this.x;
  }

  get velocity(): number {
    return this.dx;
  }

  update(v: number, dtSec: number): number {
    if (this.x === null || !(dtSec > 0)) {
      this.x = v;
      this.prevRaw = v;
      this.dx = 0;
      return v;
    }
    if (this.prevRaw !== null) {
      const rawDx = (v - this.prevRaw) / dtSec;
      this.dx += oneEuroAlpha(this.dCutoffHz, dtSec) * (rawDx - this.dx);
    }
    this.prevRaw = v;
    const cutoff = this.minCutoffHz + this.beta * Math.abs(this.dx);
    this.x += oneEuroAlpha(cutoff, dtSec) * (v - this.x);
    return this.x;
  }
}

interface Candidate {
  readonly face: FaceObservation;
  readonly eye: Vec3Mm;
}

/**
 * Bộ điều khiển có trạng thái: chọn người → lọc 3D theo thời gian khung camera → ngoại suy tới lúc vẽ
 * → ma trận chiếu lệch trục + ánh nhìn Lyra. Gọi `update()` MỖI khung vẽ.
 */
export class CupOffAxisParallaxController {
  private readonly cfg: CupOffAxisConfig;
  private readonly filters: [OneEuro1D, OneEuro1D, OneEuro1D];
  private parallaxWeight = 0;
  private lastNowMs: number | null = null;
  private lastDetectionMs: number | null = null;
  private lastSeenMs: number | null = null;
  private targetId: string | null = null;
  private targetEye: Vec3Mm | null = null;
  private pendingId: string | null = null;
  private pendingSinceMs = 0;
  private viewerCount = 0;
  private gazeEye: Vec3Mm;

  constructor(config: Partial<CupOffAxisConfig> = {}) {
    this.cfg = {
      ...DEFAULT_CUP_OFF_AXIS_CONFIG,
      ...config,
      screen: { ...DEFAULT_CUP_OFF_AXIS_CONFIG.screen, ...(config.screen ?? {}) },
      camera: { ...DEFAULT_CUP_OFF_AXIS_CONFIG.camera, ...(config.camera ?? {}) },
      micArray: { ...DEFAULT_CUP_OFF_AXIS_CONFIG.micArray, ...(config.micArray ?? {}) },
    };
    const c = this.cfg;
    const mk = () => new OneEuro1D(c.oneEuroMinCutoffHz, c.oneEuroBeta, c.oneEuroDerivativeCutoffHz);
    this.filters = [mk(), mk(), mk()];
    this.gazeEye = this.defaultEye();
  }

  public reset(): void {
    this.resetTracking();
    this.parallaxWeight = 0;
    this.lastNowMs = null;
    this.gazeEye = this.defaultEye();
  }

  public update(input: CupParallaxFrameInput): CupParallaxFrameOutput {
    const c = this.cfg;
    const nowMs = Number.isFinite(input.nowMs) ? input.nowMs : (this.lastNowMs ?? 0);
    const dtMs = this.lastNowMs === null ? 0 : Math.max(0, nowMs - this.lastNowMs);
    this.lastNowMs = nowMs;
    const alpha = c.blendTauMs <= 0 ? 1 : dtMs <= 0 ? 0 : 1 - Math.exp(-dtMs / c.blendTauMs);

    // 1) Fail-closed: thu hồi đồng ý hoặc đóng nắp che → xoá toàn bộ trạng thái theo dõi.
    if (!(input.privacy.consentGranted && !input.privacy.shutterClosed)) {
      this.resetTracking();
      this.parallaxWeight += (0 - this.parallaxWeight) * alpha;
      this.gazeEye = lerpVec(this.gazeEye, this.defaultEye(), alpha);
      return this.output(this.blendedEye(this.gazeEye), this.gazeEye, ZERO_RIG, false, 'privacy_blocked');
    }

    // 2) Kết quả dò mới: chọn người TRƯỚC, rồi mới lọc.
    const det = input.detection;
    if (det && Number.isFinite(det.timestampMs)) {
      this.ingestDetection(det, this.validDoaDeg(input));
    }

    // 3) Mất mặt quá lâu → bỏ mục tiêu, trôi về mặc định.
    const lost = this.lastSeenMs === null || nowMs - this.lastSeenMs > c.lostHoldMs;
    if (lost && this.targetId !== null) this.resetTracking();

    let predicted: Vec3Mm;
    if (!lost) {
      const filtered = this.filteredEye();
      this.gazeEye = filtered;
      predicted = this.predict(filtered, nowMs);
    } else {
      this.gazeEye = lerpVec(this.gazeEye, this.defaultEye(), alpha);
      predicted = this.gazeEye;
    }

    // 4) Trọng số thị sai.
    let reason: CupParallaxSuppressionReason = 'none';
    let target = clamp(c.parallaxStrength, 0, 1);
    if (input.parallaxEnabled === false) reason = 'disabled_by_user';
    else if (!lost && this.viewerCount >= 2) reason = 'multi_viewer';
    else if (lost) reason = 'no_face';
    if (reason !== 'none') target = 0;
    this.parallaxWeight += (target - this.parallaxWeight) * alpha;

    const rig = computeGazeRigFromEye(this.gazeEye, c.screen);
    return this.output(this.blendedEye(predicted), this.gazeEye, rig, true, reason);
  }

  // ---------------------------------------------------------------------------

  private defaultEye(): Vec3Mm {
    return { x: 0, y: 0, z: this.cfg.defaultViewerZMm };
  }

  private resetTracking(): void {
    this.filters.forEach((f) => f.reset());
    this.targetId = null;
    this.targetEye = null;
    this.pendingId = null;
    this.lastSeenMs = null;
    this.lastDetectionMs = null;
    this.viewerCount = 0;
  }

  private validDoaDeg(input: CupParallaxFrameInput): number | null {
    const d = input.doa;
    if (!d || !d.userSpeaking || input.lyraSpeaking === true || !Number.isFinite(d.azimuthDeg)) return null;
    const m = this.cfg.micArray;
    return m.doaSign * d.azimuthDeg + m.doaZeroOffsetDeg;
  }

  private clampEye(e: Vec3Mm): Vec3Mm {
    const c = this.cfg;
    return {
      x: clamp(e.x, -c.maxEyeOffsetXMm, c.maxEyeOffsetXMm),
      y: clamp(e.y, -c.maxEyeOffsetYMm, c.maxEyeOffsetYMm),
      z: clamp(e.z, c.minViewerZMm, c.maxViewerZMm),
    };
  }

  private ingestDetection(det: FaceDetectionFrame, doaDeg: number | null): void {
    const c = this.cfg;
    const candidates: Candidate[] = [];
    for (const face of det.faces) {
      const eye = gazeAnglesToViewerEye3D(face, c.camera);
      if (isFiniteVec(eye) && eye.z > 0) candidates.push({ face, eye });
    }
    this.viewerCount = candidates.filter((k) => k.face.distanceMm <= c.multiViewerMaxDistanceMm).length;

    const chosen = this.pickTarget(candidates, doaDeg, det.timestampMs);
    if (!chosen) {
      this.lastDetectionMs = det.timestampMs;
      return;
    }
    const isSwitch = this.targetId !== null && chosen.switched;
    if (isSwitch) this.filters.forEach((f) => f.resetVelocity()); // trượt mượt sang người mới, không vọt lố

    const dtSec =
      this.lastDetectionMs === null ? 0 : Math.max(0, (det.timestampMs - this.lastDetectionMs) / 1000);
    const e = this.clampEye(chosen.cand.eye);
    this.filters[0].update(e.x, dtSec);
    this.filters[1].update(e.y, dtSec);
    this.filters[2].update(e.z, dtSec);
    if (isSwitch) this.filters.forEach((f) => f.resetVelocity());

    this.targetId = chosen.cand.face.id;
    this.targetEye = chosen.cand.eye;
    this.lastSeenMs = det.timestampMs;
    this.lastDetectionMs = det.timestampMs;
  }

  private pickTarget(
    candidates: readonly Candidate[],
    doaDeg: number | null,
    tMs: number,
  ): { cand: Candidate; switched: boolean } | null {
    const c = this.cfg;
    if (candidates.length === 0) return null;

    let current = this.targetId === null ? undefined : candidates.find((k) => k.face.id === this.targetId);
    if (!current && this.targetEye) {
      // Bộ dò đổi id: ghép lại theo vị trí.
      let best: Candidate | undefined;
      let bestD = c.reassociateRadiusMm;
      for (const k of candidates) {
        const d = dist3(k.eye, this.targetEye);
        if (d <= bestD) {
          bestD = d;
          best = k;
        }
      }
      current = best;
    }

    const nearest = candidates.reduce((a, b) => (b.face.distanceMm < a.face.distanceMm ? b : a));
    let preferred: Candidate = current ?? nearest;
    if (doaDeg !== null) {
      let bestDiff = c.doaMatchToleranceDeg;
      for (const k of candidates) {
        const diff = Math.abs(azimuthFromMicArrayDeg(k.eye, c.micArray) - doaDeg);
        if (diff <= bestDiff) {
          bestDiff = diff;
          preferred = k;
        }
      }
    }

    if (current && preferred !== current) {
      if (this.pendingId === preferred.face.id) {
        if (tMs - this.pendingSinceMs >= c.targetSwitchHoldMs) {
          this.pendingId = null;
          return { cand: preferred, switched: true };
        }
      } else {
        this.pendingId = preferred.face.id;
        this.pendingSinceMs = tMs;
      }
      return { cand: current, switched: false };
    }
    this.pendingId = null;
    return { cand: preferred, switched: !current };
  }

  private filteredEye(): Vec3Mm {
    const [fx, fy, fz] = this.filters;
    return { x: fx.value ?? 0, y: fy.value ?? 0, z: fz.value ?? this.cfg.defaultViewerZMm };
  }

  /** Ngoại suy liên tục tới thời điểm vẽ: (now − t_khung + lead), có trần thời gian và trần độ dịch. */
  private predict(filtered: Vec3Mm, nowMs: number): Vec3Mm {
    const c = this.cfg;
    if (this.lastDetectionMs === null) return filtered;
    const horizonSec =
      clamp(nowMs - this.lastDetectionMs + Math.max(0, c.latencyLeadMs), 0, Math.max(0, c.maxPredictionMs)) / 1000;
    let lx = this.filters[0].velocity * horizonSec;
    let ly = this.filters[1].velocity * horizonSec;
    let lz = this.filters[2].velocity * horizonSec;
    const len = Math.hypot(lx, ly, lz);
    const maxLead = Math.max(0, c.maxLeadDisplacementMm);
    if (len > maxLead && len > 0) {
      const s = maxLead / len;
      lx *= s;
      ly *= s;
      lz *= s;
    }
    return this.clampEye({ x: filtered.x + lx, y: filtered.y + ly, z: filtered.z + lz });
  }

  private blendedEye(eye: Vec3Mm): Vec3Mm {
    return lerpVec(this.defaultEye(), eye, this.parallaxWeight);
  }

  private output(
    effectiveEyeMm: Vec3Mm,
    gazeEyeMm: Vec3Mm,
    gazeRig: GazeRigOutput,
    cameraIndicatorActive: boolean,
    reason: CupParallaxSuppressionReason,
  ): CupParallaxFrameOutput {
    const c = this.cfg;
    const s = c.sceneUnitsPerMm;
    const eyeScene = { x: effectiveEyeMm.x * s, y: effectiveEyeMm.y * s, z: effectiveEyeMm.z * s };
    return {
      effectiveEyeMm,
      gazeEyeMm,
      cameraPositionScene: eyeScene,
      projectionMatrix: buildOffAxisProjectionMatrix(
        eyeScene,
        c.screen.widthMm * s,
        c.screen.heightMm * s,
        c.nearMm * s,
        c.farMm * s,
      ),
      parallaxWeight: this.parallaxWeight,
      gazeRig,
      activeFaceId: cameraIndicatorActive ? this.targetId : null,
      cameraIndicatorActive,
      parallaxSuppressionReason: reason,
    };
  }
}
