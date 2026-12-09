/**
 * useAvatarAnimation.ts — Tư thế thân thể của avatar (U33: Blendspace 1D + pha theo quãng đường)
 * ==============================================================================================
 * Sinh tư thế đi/chạy/nhảy/vẫy bằng công thức (procedural) hoặc clip ngoài (Mixamo/VRMA)
 * và áp thẳng lên xương humanoid đã chuẩn hoá của VRM.
 *
 * U33:
 * - Một biến pha chuẩn hoá dùng chung `gaitPhase ∈ [0, 1)` tiến theo quãng đường dịch chuyển
 *   thực tế (`stepDist / effectiveStride`), dùng chung cho cả tư thế công thức lẫn clip
 *   `walk`/`run` đã đo độ lệch pha lúc `registerClip()` — không bao giờ reset pha khi chuyển
 *   `walk ↔ run`.
 * - Blendspace 1D theo vận tốc thực `v`:
 *   `[0, WALK_SPEED]` trộn `idle ↔ walk`, `[WALK_SPEED, RUN_SPEED]` trộn `walk ↔ run`.
 * - Giữ tương thích ngược 100% cho lời gọi `setState`/`setMotionWeight` (CupApp.vue & test cũ).
 */
import type { VRM } from "@pixiv/three-vrm";
import { Vector3 } from "three";
import {
  sampleHipsPosition,
  sampleRetargetedClip,
  type RetargetedClip,
  CONTROLLED_BONES,
  UPPER_BODY_CLIP_BONES,
  type ControlledBone,
  type Euler3,
  type Pose,
  type Vector3Tuple,
} from "./mixamoRetarget";
import { FootPlantIK, type LocomotionState } from "./footPlantIK";

export type { LocomotionState };

export type GestureName = "wave" | "nod" | "shake";

export type AvatarClipState = LocomotionState | "wave" | "thinking";

/** Các xương mà lớp này điều khiển (U32: chi, hông, cổ tay, vai và chuỗi thân giữa; giữ neck/head ngoài danh sách). */
export {
  CONTROLLED_BONES,
  UPPER_BODY_CLIP_BONES,
  type ControlledBone,
  type Euler3,
  type Pose,
};

/** Tần số bước mỗi giây cho từng trạng thái */
export const STRIDE_HZ: Record<LocomotionState, number> = {
  idle: 0,
  walk: 1.05,
  run: 1.8,
  jump: 0,
  dangle: 0,
};

/** Tốc độ tịnh tiến tiêu chuẩn (phần chiều rộng màn hình / giây) */
export const WALK_SPEED = 0.085;
export const RUN_SPEED = 0.24;

export const LOCOMOTION_SPEED: Record<LocomotionState, number> = {
  idle: 0,
  walk: WALK_SPEED,
  run: RUN_SPEED,
  jump: 0,
  dangle: 0,
};

/** Độ dài bước chuẩn hoá cho từng trạng thái (quãng đường di chuyển / chu kỳ bước) */
export const STRIDE_LENGTH: Record<LocomotionState, number> = {
  idle: 0,
  walk: WALK_SPEED / 1.05,
  run: RUN_SPEED / 1.8,
  jump: 0,
  dangle: 0,
};

/** H1 (D56): Tỉ lệ avatar & bề rộng khung nhìn tham chiếu (16:9, fov=30°, z=5.8) nơi STRIDE_LENGTH được hiệu chỉnh. */
export const REFERENCE_AVATAR_SCALE = 0.45;
export const REFERENCE_VIEW_WIDTH = 2 * 5.8 * Math.tan((30 * Math.PI) / 360) * (16 / 9);

/**
 * H1 (D56): Quy đổi hệ số độ dài bước theo `avatarScale` và bề rộng khung nhìn world `viewWidthWorld`
 * để tốc độ phát clip luôn khớp vận tốc gốc ở mọi tỉ lệ hiển thị.
 */
export function computeStrideScale(
  avatarScale: number,
  viewWidthWorld = REFERENCE_VIEW_WIDTH,
): number {
  if (
    !Number.isFinite(avatarScale) ||
    avatarScale <= 0 ||
    !Number.isFinite(viewWidthWorld) ||
    viewWidthWorld <= 0
  ) {
    return 1;
  }
  const raw = (avatarScale / REFERENCE_AVATAR_SCALE) * (REFERENCE_VIEW_WIDTH / viewWidthWorld);
  return Math.min(Math.max(raw, 0.1), 10);
}

/** Thời gian chuyển mượt giữa hai trạng thái (giây) */
const CROSSFADE_SECONDS = 0.28;

export interface AvatarAnimationOptions {
  /**
   * Bật mặc định trong build sản phẩm (U33).
   * Tham số này chỉ để test đối chứng âm tái hiện hành vi reset `stateTime` cũ.
   */
  blendspace?: boolean;
}

export interface BlendspaceWeights {
  walkWeight: number;
  runWeight: number;
  effectiveStride: number;
}

/**
 * Foot-plant có đang bật không — công tắc A/B của mục U30.
 */
export function footPlantEnabled(): boolean {
  return (globalThis as unknown as Record<string, unknown>).LIVA_FOOT_PLANT !== false;
}

function smoothstep01(value: number): number {
  const clamped = Math.min(1, Math.max(0, value));
  return clamped * clamped * (3 - 2 * clamped);
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

/**
 * U33d: Nội suy pha bước chân chuẩn hoá trong `[0, 1)` theo `alpha ∈ [0, 1]`,
 * có xử lý quay vòng (pha đi từ `0.98 → 0.02` tiến qua `1.0 → 0.0`, không đi lùi).
 */
export function interpolateGaitPhase(
  prevPhase: number,
  currPhase: number,
  alpha: number,
): number {
  const safePrev = Number.isFinite(prevPhase) ? ((prevPhase % 1) + 1) % 1 : 0;
  const safeCurr = Number.isFinite(currPhase) ? ((currPhase % 1) + 1) % 1 : 0;
  const safeAlpha = Number.isFinite(alpha) ? Math.min(1, Math.max(0, alpha)) : 1;
  let delta = safeCurr - safePrev;
  if (delta < -0.5) delta += 1;
  else if (delta > 0.5) delta -= 1;
  return (((safePrev + delta * safeAlpha) % 1) + 1) % 1;
}

/**
 * Tính trọng số blendspace 1D và độ dài bước hiệu dụng theo vận tốc thực `speed`.
 */
export function computeBlendspaceWeights(speed: number, strideScale = 1): BlendspaceWeights {
  const safeSpeed = Number.isFinite(speed) && speed > 0 ? speed : 0;
  const safeStrideScale =
    Number.isFinite(strideScale) && strideScale > 0
      ? Math.min(Math.max(strideScale, 0.1), 10)
      : 1;
  const walkWeight = safeSpeed <= WALK_SPEED ? smoothstep01(safeSpeed / WALK_SPEED) : 1;
  const runWeight = safeSpeed <= WALK_SPEED
    ? 0
    : smoothstep01((safeSpeed - WALK_SPEED) / (RUN_SPEED - WALK_SPEED));

  const effectiveStride = lerp(STRIDE_LENGTH.walk, STRIDE_LENGTH.run, runWeight) * safeStrideScale;
  return { walkWeight, runWeight, effectiveStride };
}

/**
 * Đo độ lệch pha chuẩn hoá `[0, 1)` của một clip `walk`/`run` để đồng bộ với quy ước
 * `gaitPhase = 0.25` tương ứng cực đại vung đùi trái ra trước (`leftUpperLeg.x` nhỏ nhất).
 * Clip hằng hoặc thiếu track `leftUpperLeg` trả về `0`.
 */
export function measureClipPhaseOffset(clip: RetargetedClip): number {
  if (!Number.isFinite(clip.duration) || clip.duration <= 0) return 0;
  const legTrack = clip.tracks.leftUpperLeg;
  if (!legTrack || legTrack.times.length < 2) return 0;

  const SAMPLES = 32;
  let minVal = Infinity;
  let maxVal = -Infinity;
  let minIdx = 0;

  for (let i = 0; i < SAMPLES; i++) {
    const t = (i / SAMPLES) * clip.duration;
    const pose = sampleRetargetedClip(clip, t, true);
    const x = pose.leftUpperLeg?.[0];
    if (x === undefined || !Number.isFinite(x)) continue;
    if (x < minVal) {
      minVal = x;
      minIdx = i;
    }
    if (x > maxVal) {
      maxVal = x;
    }
  }

  if (!Number.isFinite(minVal) || !Number.isFinite(maxVal) || maxVal - minVal < 1e-4) {
    return 0;
  }

  const uPeak = minIdx / SAMPLES;
  return ((uPeak - 0.25) % 1 + 1) % 1;
}

export interface AvatarAnimationApi {
  setState: (state: LocomotionState) => void;
  /** Tốc độ hiện tại / tốc độ cực đại, dùng để đồng bộ nhịp và độ rộng bước. */
  setMotionWeight: (weight: number) => void;
  /**
   * U33: đồng bộ 1:1 bước cố định locomotion vào pha bước & blendspace 1D.
   * `stepDistance` là quãng đường mặt phẳng thực sự đi được trong bước cố định `fixedDelta`.
   */
  updateLocomotionStep?: (
    stepDistance: number,
    speed: number,
    airborne: boolean,
    fixedDelta: number,
  ) => void;
  /** U33d: Truyền phần dư nội suy `alpha ∈ [0, 1]` từ bộ bước cố định 120 Hz để đồng bộ pha vẽ. */
  setLocomotionAlpha?: (alpha: number) => void;
  /** H1 (D56): Cập nhật hệ số độ dài bước theo `avatarScale` và bề rộng khung nhìn world. */
  setStrideScale?: (avatarScale: number, viewWidthWorld?: number) => void;
  getStrideScale?: () => number;
  getMotionWeight: () => number;
  getStridePhase: () => number;
  getGaitPhase?: () => number;
  /** U33d: Pha bước chân đã nội suy theo `alpha` đang dùng khi lấy mẫu clip/tư thế vẽ. */
  getRenderGaitPhase?: () => number;
  getBlendspaceWeights?: () => BlendspaceWeights;
  getClipPhaseOffset?: (state: "walk" | "run") => number;
  getThinkingWeight?: () => number;
  motionWeight?: number;
  stridePhase?: number;
  thinkingWeight?: number;
  getState: () => LocomotionState;
  playGesture: (name: GestureName) => void;
  setInspecting: (active: boolean) => void;
  setThinking: (active: boolean) => void;
  /** Áp tư thế cho khung hình hiện tại. Gọi từ vòng lặp render. */
  update: (vrm: VRM | null, delta: number) => void;
  /** Đăng ký clip ngoài (Mixamo/VRMA) cho một trạng thái; ghi đè tư thế công thức. */
  registerClip: (state: AvatarClipState, clip: RetargetedClip) => void;
  hasClip: (state: AvatarClipState) => boolean;
  /** `true` khi tư thế đang áp có xương thân giữa (`spine`/`chest`/`upperChest`) đến từ clip. */
  isUpperBodyDrivenByClip: () => boolean;
  /** Ảnh chụp tư thế đang áp — dùng để kiểm thử, không dùng khi chạy thật. */
  debugPose: () => Pose;
  reset: () => void;
}

// ═══════════════════════════════════════════
//  Các tư thế công thức
// ═══════════════════════════════════════════

const ARM_DOWN_LEFT = -1.22;
const ARM_DOWN_RIGHT = 1.22;

function poseIdle(t: number): Pose {
  const sway = Math.sin(t * 0.55) * 0.012;
  const armIdle = Math.sin(t * 0.42) * 0.02;
  return {
    hips: [0, 0, sway],
    leftUpperArm: [armIdle, 0, ARM_DOWN_LEFT],
    rightUpperArm: [-armIdle, 0, ARM_DOWN_RIGHT],
    leftLowerArm: [0, 0, -0.08],
    rightLowerArm: [0, 0, 0.08],
    leftUpperLeg: [0, 0, 0.02],
    rightUpperLeg: [0, 0, -0.02],
    leftLowerLeg: [0.02, 0, 0],
    rightLowerLeg: [0.02, 0, 0],
    leftFoot: [0, 0, 0],
    rightFoot: [0, 0, 0],
  };
}

function poseStride(phase: number, intensity: number): Pose {
  const s = Math.sin(phase);
  const sOpposite = Math.sin(phase + Math.PI);

  const kneeLeft = (Math.max(0, -s) * 1.15 + 0.05) * intensity;
  const kneeRight = (Math.max(0, -sOpposite) * 1.15 + 0.05) * intensity;

  const footLeft = (s > 0 ? s * 0.22 : s * 0.28) * intensity;
  const footRight = (sOpposite > 0 ? sOpposite * 0.22 : sOpposite * 0.28) * intensity;

  const elbowLeft = -Math.max(0, -sOpposite) * 0.45 * intensity;
  const elbowRight = -Math.max(0, -s) * 0.45 * intensity;

  const lean = 0.22 * intensity;

  return {
    hips: [-lean, -s * 0.06 * intensity, s * 0.045 * intensity],
    leftUpperLeg: [-s * 0.72 * intensity, 0, 0.02],
    rightUpperLeg: [-sOpposite * 0.72 * intensity, 0, -0.02],
    leftLowerLeg: [kneeLeft, 0, 0],
    rightLowerLeg: [kneeRight, 0, 0],
    leftFoot: [footLeft, 0, 0],
    rightFoot: [footRight, 0, 0],
    leftUpperArm: [-sOpposite * 0.55 * intensity, 0, ARM_DOWN_LEFT + 0.22 * intensity],
    rightUpperArm: [-s * 0.55 * intensity, 0, ARM_DOWN_RIGHT - 0.22 * intensity],
    leftLowerArm: [elbowLeft, 0, -0.22 - 0.4 * intensity],
    rightLowerArm: [elbowRight, 0, 0.22 + 0.4 * intensity],
  };
}

function poseJump(): Pose {
  return {
    hips: [-0.12, 0, 0],
    leftUpperLeg: [-0.62, 0, 0.12],
    rightUpperLeg: [-0.62, 0, -0.12],
    leftLowerLeg: [0.95, 0, 0],
    rightLowerLeg: [0.95, 0, 0],
    leftFoot: [-0.25, 0, 0],
    rightFoot: [-0.25, 0, 0],
    leftUpperArm: [-0.5, 0, -0.75],
    rightUpperArm: [-0.5, 0, 0.75],
    leftLowerArm: [0, 0, -0.35],
    rightLowerArm: [0, 0, 0.35],
  };
}

/**
 * Dáng bị nhấc gáy lên (kéo avatar bằng chuột hoặc chạm).
 *
 * Avatar thường được nhìn từ chính diện, nên dáng này phải đọc được từ phía trước:
 * - hai gối khép, cẳng chân đung đưa so le;
 * - tay buông gần sát người (z ±1,12, so với ±1,22 lúc đứng yên), hơi đưa ra trước.
 *
 * Bản cũ co gối ra trước (nhìn chính diện không thấy) và dang tay khoảng 37° dưới phương
 * ngang, nên trông như một ngôi sao cứng đơ. Chủ dự án xem trên Pi 5 ngày 09/12/2026 và
 * yêu cầu làm lại (`test_runs/lead_PI_K74_0912.md` trên hub, mục 8).
 */
function poseDangle(t: number): Pose {
  const legFlutter = Math.sin(t * 3.2) * 0.1;
  const legFlutterAlt = Math.sin(t * 3.2 + Math.PI) * 0.1;
  const armSwing = Math.sin(t * 2.4) * 0.05;
  const bodySway = Math.sin(t * 1.8) * 0.025;

  return {
    hips: [-0.06, 0, bodySway],
    leftUpperLeg: [-0.16 + legFlutter * 0.4, 0, -0.05],
    rightUpperLeg: [-0.16 + legFlutterAlt * 0.4, 0, 0.05],
    leftLowerLeg: [0.32 + legFlutter, 0, 0],
    rightLowerLeg: [0.32 + legFlutterAlt, 0, 0],
    leftFoot: [-0.35, 0, 0],
    rightFoot: [-0.35, 0, 0],
    leftUpperArm: [-0.22 + armSwing, 0, -1.12],
    rightUpperArm: [-0.22 - armSwing, 0, 1.12],
    leftLowerArm: [-0.45, 0, -0.12],
    rightLowerArm: [-0.45, 0, 0.12],
  };
}

function basePose(state: LocomotionState, t: number, phase: number, motionWeight: number): Pose {
  const motionEnvelope = smoothstep01(motionWeight);
  switch (state) {
    case "walk":
      return poseStride(phase, 0.72 * motionEnvelope);
    case "run":
      return poseStride(phase, motionEnvelope);
    case "jump":
      return poseJump();
    case "dangle":
      return poseDangle(t);
    default:
      return poseIdle(t);
  }
}

// ═══════════════════════════════════════════
//  Trộn tư thế
// ═══════════════════════════════════════════

const ZERO_VEC: Vector3Tuple = [0, 0, 0];

function lerpVec3(a: Vector3Tuple, b: Vector3Tuple, t: number): Vector3Tuple {
  return [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)];
}

/** Trộn hai tư thế; xương chỉ có ở một bên vẫn được nội suy từ 0. */
function blendPose(from: Pose, to: Pose, weight: number): Pose {
  const out: Record<string, Euler3> = {};
  for (const bone of CONTROLLED_BONES) {
    const a = from[bone];
    const b = to[bone];
    if (!a && !b) continue;
    const av = a ?? ([0, 0, 0] as const);
    const bv = b ?? ([0, 0, 0] as const);
    out[bone] = [
      lerp(av[0], bv[0], weight),
      lerp(av[1], bv[1], weight),
      lerp(av[2], bv[2], weight),
    ];
  }
  return out as Pose;
}

function applyGesture(pose: Pose, gesture: GestureName | null, progress: number): Pose {
  if (!gesture) return pose;

  const envelope = progress < 0.18
    ? progress / 0.18
    : progress > 0.72
      ? Math.max(0, (1 - progress) / 0.28)
      : 1;

  if (gesture === "wave") {
    const swing = Math.sin(progress * Math.PI * 8) * 0.42 * envelope;
    const raised = -1.5;
    return {
      ...pose,
      rightUpperArm: [-0.35 * envelope, 0, raised * envelope + ARM_DOWN_RIGHT * (1 - envelope)],
      rightLowerArm: [0, swing, 0.55 * envelope],
    };
  }

  if (gesture === "shake") {
    const shake = Math.sin(progress * Math.PI * 4) * 0.16 * envelope;
    const hips = pose.hips ?? ([0, 0, 0] as const);
    return { ...pose, hips: [hips[0], hips[1] + shake, hips[2]] };
  }

  const nod = Math.sin(progress * Math.PI * 4) * 0.06 * envelope;
  const hips = pose.hips ?? ([0, 0, 0] as const);
  return { ...pose, hips: [hips[0] + nod, hips[1], hips[2]] };
}

function applyInspection(pose: Pose): Pose {
  const hips = pose.hips ?? ([0, 0, 0] as const);
  return {
    ...pose,
    hips: [Math.min(hips[0], -0.12), hips[1], hips[2]],
    rightUpperArm: [-0.92, 0, 0.38],
    rightLowerArm: [-0.18, 0, 0.2],
  };
}

const GESTURE_SECONDS = 1.6;

function isGroundState(s: LocomotionState): s is "idle" | "walk" | "run" {
  return s === "idle" || s === "walk" || s === "run";
}

export function useAvatarAnimation(options: AvatarAnimationOptions = {}): AvatarAnimationApi {
  const useBlendspace = options.blendspace !== false;

  let state: LocomotionState = "idle";
  let previousState: LocomotionState = "idle";
  let crossfade = 1;
  let clock = 0;
  let gaitPhase = 0;
  let prevGaitPhase = 0;
  let locomotionAlpha = 1;
  let stridePhase = 0;
  let stateTime = 0;
  let previousStateTime = 0;
  let motionWeight = 1;

  let drivenByFixedStep = false;
  let strideScale = 1;
  let prevBlendWeights: BlendspaceWeights = computeBlendspaceWeights(0);
  let lastBlendWeights: BlendspaceWeights = computeBlendspaceWeights(0);
  let walkPhaseOffset = 0;
  let runPhaseOffset = 0;

  let gesture: GestureName | null = null;
  let gestureTime = 0;
  let inspecting = false;
  let thinking = false;
  let thinkingWeight = 0;
  let thinkingTime = 0;

  let lastApplied: Pose = {};
  let upperBodyDrivenByClip = false;
  const clips = new Map<AvatarClipState, RetargetedClip>();
  const footPlantIk = new FootPlantIK();
  let footPlantVrm: VRM | null = null;
  let hipsRestPosition: Vector3Tuple | null = null;

  function ensureHipsRestPosition(vrm: VRM, hipsNode: { position: { x: number; y: number; z: number } }): Vector3Tuple {
    if (footPlantVrm === vrm && hipsRestPosition) {
      return hipsRestPosition;
    }
    footPlantVrm = vrm;
    const humanoidWithRest = vrm.humanoid as unknown as {
      normalizedRestPose?: { hips?: { position?: readonly number[] } };
    };
    const restPos = humanoidWithRest?.normalizedRestPose?.hips?.position;
    if (
      Array.isArray(restPos) &&
      restPos.length >= 3 &&
      Number.isFinite(restPos[0]) &&
      Number.isFinite(restPos[1]) &&
      Number.isFinite(restPos[2])
    ) {
      hipsRestPosition = [restPos[0], restPos[1], restPos[2]];
    } else {
      hipsRestPosition = [hipsNode.position.x, hipsNode.position.y, hipsNode.position.z];
    }
    footPlantIk.reset();
    return hipsRestPosition;
  }

  function getRenderGaitPhase(): number {
    return drivenByFixedStep
      ? interpolateGaitPhase(prevGaitPhase, gaitPhase, locomotionAlpha)
      : gaitPhase;
  }

  function setLocomotionAlpha(alpha: number) {
    locomotionAlpha = Number.isFinite(alpha) ? Math.min(1, Math.max(0, alpha)) : 1;
    if (drivenByFixedStep) {
      stridePhase = getRenderGaitPhase() * Math.PI * 2;
    }
  }

  function setState(next: LocomotionState) {
    drivenByFixedStep = false;
    prevGaitPhase = gaitPhase;
    prevBlendWeights = lastBlendWeights;
    locomotionAlpha = 1;
    if (next === state) return;
    previousState = state;
    previousStateTime = stateTime;
    state = next;
    stateTime = 0;
    crossfade = 0;
  }

  function setMotionWeight(weight: number) {
    const safe = Number.isFinite(weight) ? weight : 0;
    motionWeight = Math.min(1, Math.max(0, safe));
  }

  function setStrideScale(avatarScale: number, viewWidthWorld = REFERENCE_VIEW_WIDTH) {
    strideScale = computeStrideScale(avatarScale, viewWidthWorld);
  }

  function updateLocomotionStep(
    stepDistance: number,
    speed: number,
    airborne: boolean,
  ) {
    drivenByFixedStep = true;
    const safeStep = Number.isFinite(stepDistance) && stepDistance > 0 ? stepDistance : 0;
    const safeSpeed = Number.isFinite(speed) && speed > 0 ? speed : 0;
    const weights = computeBlendspaceWeights(safeSpeed, strideScale);
    prevBlendWeights = lastBlendWeights;
    lastBlendWeights = weights;
    prevGaitPhase = gaitPhase;

    if (state === "dangle") return;

    const nextState: LocomotionState = airborne
      ? "jump"
      : safeSpeed <= 1e-4
        ? "idle"
        : weights.runWeight >= 0.5
          ? "run"
          : "walk";

    if (nextState !== state) {
      if (!useBlendspace || !isGroundState(nextState) || !isGroundState(state)) {
        previousState = state;
        previousStateTime = stateTime;
        state = nextState;
        stateTime = 0;
        crossfade = 0;
      } else {
        // Trong blendspace 1D, chuyển đổi giữa idle/walk/run diễn ra liên tục theo `actualSpeed`
        // trên cùng một `gaitPhase`, không reset pha hay nhảy thời gian clip.
        state = nextState;
      }
    }

    if (airborne) {
      motionWeight = 1;
    } else if (safeSpeed <= 1e-4) {
      motionWeight = 0;
    } else if (weights.runWeight >= 0.5) {
      motionWeight = Math.min(1, safeSpeed / RUN_SPEED);
    } else {
      motionWeight = Math.min(1, safeSpeed / WALK_SPEED);
    }

    if (!airborne && safeStep > 0 && weights.effectiveStride > 0) {
      gaitPhase = (gaitPhase + safeStep / weights.effectiveStride) % 1;
      stridePhase = getRenderGaitPhase() * Math.PI * 2;
    } else {
      stridePhase = gaitPhase * Math.PI * 2;
    }
  }

  function playGesture(name: GestureName) {
    gesture = name;
    gestureTime = 0;
  }

  function setThinking(active: boolean) {
    if (active && !thinking) thinkingTime = 0;
    thinking = active;
  }

  function registerClip(clipState: AvatarClipState, clip: RetargetedClip) {
    clips.set(clipState, clip);
    if (clipState === "walk") {
      walkPhaseOffset = measureClipPhaseOffset(clip);
    } else if (clipState === "run") {
      runPhaseOffset = measureClipPhaseOffset(clip);
    }
  }

  function hasActiveLocomotionClip(): boolean {
    if (clips.has(state)) return true;
    if (useBlendspace && (state === "walk" || state === "run")) {
      return (lastBlendWeights.walkWeight > 0 && clips.has("walk"))
        || (lastBlendWeights.runWeight > 0 && clips.has("run"));
    }
    return false;
  }

  function applyFootPlant(vrm: VRM, delta: number, hipsOffset: Vector3Tuple) {
    const humanoid = vrm.humanoid;
    const scene = vrm.scene;
    const hips = humanoid?.getNormalizedBoneNode("hips");
    const hasNonZeroOffset = hipsOffset[0] !== 0 || hipsOffset[1] !== 0 || hipsOffset[2] !== 0;

    if (!footPlantEnabled()) {
      footPlantIk.reset();
      // Trả `hips` về tư thế gốc (+ offset của clip nếu đang phát clip có hipsPosition)
      if (hips?.position && footPlantVrm === vrm && hipsRestPosition && (state !== "walk" && state !== "run" || hasActiveLocomotionClip())) {
        hips.position.set(
          hipsRestPosition[0] + hipsOffset[0],
          hipsRestPosition[1] + hipsOffset[1],
          hipsRestPosition[2] + hipsOffset[2],
        );
      }
      return;
    }

    if (!humanoid || !scene || !hasActiveLocomotionClip() || (state !== "walk" && state !== "run")) {
      footPlantIk.reset();
      if (hips?.position && footPlantVrm === vrm && hipsRestPosition && (state !== "walk" && state !== "run" || hasNonZeroOffset)) {
        hips.position.set(
          hipsRestPosition[0] + hipsOffset[0],
          hipsRestPosition[1] + hipsOffset[1],
          hipsRestPosition[2] + hipsOffset[2],
        );
      }
      return;
    }
    const leftFoot = humanoid.getNormalizedBoneNode("leftFoot");
    const rightFoot = humanoid.getNormalizedBoneNode("rightFoot");
    if (!hips?.parent || !leftFoot || !rightFoot) return;

    const rest = ensureHipsRestPosition(vrm, hips);
    const baseHipsPos: Vector3Tuple = [
      rest[0] + hipsOffset[0],
      rest[1] + hipsOffset[1],
      rest[2] + hipsOffset[2],
    ];
    hips.position.set(baseHipsPos[0], baseHipsPos[1], baseHipsPos[2]);
    scene.updateWorldMatrix(true, true);
    const leftWorld = leftFoot.getWorldPosition(new Vector3());
    const rightWorld = rightFoot.getWorldPosition(new Vector3());
    const correction = footPlantIk.update({
      state,
      leftFoot: leftWorld,
      rightFoot: rightWorld,
      delta,
    });
    if (correction.x === 0 && correction.y === 0 && correction.z === 0) return;

    const currentLocal = hips.parent.worldToLocal(leftWorld.clone());
    const correctedLocal = hips.parent.worldToLocal(
      leftWorld.clone().add(new Vector3(correction.x, correction.y, correction.z)),
    );
    correctedLocal.sub(currentLocal);
    hips.position.set(
      baseHipsPos[0] + correctedLocal.x,
      baseHipsPos[1] + correctedLocal.y,
      baseHipsPos[2] + correctedLocal.z,
    );
  }

  interface SampledPose {
    pose: Pose;
    hipsOffset: Vector3Tuple;
  }

  function sampleClipHipsAtTime(
    clip: RetargetedClip | undefined,
    time: number,
    loop: boolean,
    dropY = false,
  ): Vector3Tuple {
    if (!clip || clip.duration <= 0) return ZERO_VEC;
    const sampled = sampleHipsPosition(clip, time, loop);
    if (!sampled) return ZERO_VEC;
    // U32 / D16: bỏ trục Y của clip `jump` để tránh nhảy đúp với parabol `JUMP_HEIGHT` của `useAvatarLocomotion`.
    return dropY ? [sampled[0], 0, sampled[2]] : sampled;
  }

  function blendSampledPose(from: SampledPose, to: SampledPose, weight: number): SampledPose {
    return {
      pose: blendPose(from.pose, to.pose, weight),
      hipsOffset: lerpVec3(from.hipsOffset, to.hipsOffset, weight),
    };
  }

  function sampleClipAtPhase(
    clipState: "walk" | "run",
    renderPhase = getRenderGaitPhase(),
  ): SampledPose {
    const intensity = clipState === "run" ? 1 : 0.72;
    const procedural = poseStride(renderPhase * Math.PI * 2, intensity);
    const clip = clips.get(clipState);
    if (!clip || clip.duration <= 0) {
      return { pose: procedural, hipsOffset: ZERO_VEC };
    }
    const offset = clipState === "walk" ? walkPhaseOffset : runPhaseOffset;
    const syncedTime = ((renderPhase + offset) % 1) * clip.duration;
    return {
      pose: { ...procedural, ...sampleRetargetedClip(clip, syncedTime, true) },
      hipsOffset: sampleClipHipsAtTime(clip, syncedTime, true),
    };
  }

  function sampleIdlePose(time: number): SampledPose {
    const procedural = poseIdle(clock);
    const clip = clips.get("idle");
    if (!clip) {
      return { pose: procedural, hipsOffset: ZERO_VEC };
    }
    return {
      pose: { ...procedural, ...sampleRetargetedClip(clip, time, true) },
      hipsOffset: sampleClipHipsAtTime(clip, time, true),
    };
  }

  function evaluateGroundBlendspace(weights: BlendspaceWeights, idleTime: number): SampledPose {
    if (weights.runWeight > 0) {
      const runSample = sampleClipAtPhase("run");
      if (weights.runWeight >= 1) return runSample;
      const walkSample = sampleClipAtPhase("walk");
      return blendSampledPose(walkSample, runSample, weights.runWeight);
    }

    const idleSample = sampleIdlePose(idleTime);
    if (weights.walkWeight <= 0) return idleSample;
    const walkSample = sampleClipAtPhase("walk");
    if (weights.walkWeight >= 1) return walkSample;
    return blendSampledPose(idleSample, walkSample, weights.walkWeight);
  }

  function update(vrm: VRM | null, delta: number) {
    const safeDelta = Number.isFinite(delta) && delta > 0 ? Math.min(delta, 1.0) : 0;
    clock += safeDelta;

    const currentPlaybackRate = state === "walk" || state === "run" ? motionWeight : 1;
    const previousPlaybackRate = previousState === "walk" || previousState === "run"
      ? motionWeight
      : 1;
    stateTime += safeDelta * currentPlaybackRate;
    previousStateTime += safeDelta * previousPlaybackRate;

    if (!drivenByFixedStep) {
      const isCurrentLocomotion = state === "walk" || state === "run";
      const isPrevLocomotion = previousState === "walk" || previousState === "run";

      const activeStrideLength = isCurrentLocomotion
        ? crossfade < 1 && isPrevLocomotion
          ? lerp(STRIDE_LENGTH[previousState], STRIDE_LENGTH[state], crossfade)
          : STRIDE_LENGTH[state]
        : crossfade < 1 && isPrevLocomotion
          ? STRIDE_LENGTH[previousState]
          : 0;

      const nominalSpeed = isCurrentLocomotion
        ? crossfade < 1 && isPrevLocomotion
          ? lerp(LOCOMOTION_SPEED[previousState], LOCOMOTION_SPEED[state], crossfade)
          : LOCOMOTION_SPEED[state]
        : crossfade < 1 && isPrevLocomotion
          ? (1 - crossfade) * LOCOMOTION_SPEED[previousState]
          : 0;

      const currentSpeed = nominalSpeed * motionWeight;
      lastBlendWeights = computeBlendspaceWeights(currentSpeed, strideScale);

      if (activeStrideLength > 0 && currentSpeed > 0 && safeDelta > 0) {
        const deltaDistance = currentSpeed * safeDelta;
        gaitPhase = (gaitPhase + deltaDistance / (activeStrideLength * strideScale)) % 1;
        stridePhase = gaitPhase * Math.PI * 2;
      }
    } else {
      stridePhase = getRenderGaitPhase() * Math.PI * 2;
    }

    if (crossfade < 1) {
      crossfade = Math.min(1, crossfade + safeDelta / CROSSFADE_SECONDS);
    }
    const thinkingTarget = thinking ? 1 : 0;
    if (thinkingWeight < thinkingTarget) {
      thinkingWeight = Math.min(thinkingTarget, thinkingWeight + safeDelta / CROSSFADE_SECONDS);
    } else if (thinkingWeight > thinkingTarget) {
      thinkingWeight = Math.max(thinkingTarget, thinkingWeight - safeDelta / CROSSFADE_SECONDS);
    }
    if (thinking || thinkingWeight > 0) thinkingTime += safeDelta;

    const legacySampleForState = (poseState: LocomotionState, time: number): SampledPose => {
      const procedural = basePose(poseState, clock, stridePhase, motionWeight);
      const clip = clips.get(poseState);
      if (!clip) return { pose: procedural, hipsOffset: ZERO_VEC };
      const loop = poseState !== "jump";
      return {
        pose: { ...procedural, ...sampleRetargetedClip(clip, time, loop) },
        hipsOffset: sampleClipHipsAtTime(clip, time, loop, poseState === "jump"),
      };
    };

    let sampled: SampledPose;
    if (!useBlendspace) {
      const target = legacySampleForState(state, stateTime);
      sampled = crossfade >= 1
        ? target
        : blendSampledPose(legacySampleForState(previousState, previousStateTime), target, crossfade);
    } else if (drivenByFixedStep && isGroundState(state)) {
      const renderWeights: BlendspaceWeights = {
        walkWeight: lerp(prevBlendWeights.walkWeight, lastBlendWeights.walkWeight, locomotionAlpha),
        runWeight: lerp(prevBlendWeights.runWeight, lastBlendWeights.runWeight, locomotionAlpha),
        effectiveStride: lerp(
          prevBlendWeights.effectiveStride,
          lastBlendWeights.effectiveStride,
          locomotionAlpha,
        ),
      };
      const groundSample = evaluateGroundBlendspace(renderWeights, clock);
      if (crossfade < 1 && !isGroundState(previousState)) {
        sampled = blendSampledPose(
          legacySampleForState(previousState, previousStateTime),
          groundSample,
          crossfade,
        );
      } else {
        sampled = groundSample;
      }
    } else {
      const phaseSyncedSample = (poseState: LocomotionState, time: number): SampledPose => {
        if (poseState === "walk" || poseState === "run") {
          const speedForState = LOCOMOTION_SPEED[poseState] * motionWeight;
          const weights = computeBlendspaceWeights(speedForState, strideScale);
          if (poseState === "walk") {
            const walkSample = sampleClipAtPhase("walk");
            return weights.walkWeight >= 1
              ? walkSample
              : blendSampledPose(sampleIdlePose(time), walkSample, weights.walkWeight);
          }
          return evaluateGroundBlendspace(weights, time);
        }
        if (poseState === "idle") {
          return sampleIdlePose(time);
        }
        return legacySampleForState(poseState, time);
      };

      const target = phaseSyncedSample(state, stateTime);
      sampled = crossfade >= 1
        ? target
        : blendSampledPose(phaseSyncedSample(previousState, previousStateTime), target, crossfade);
    }

    let { pose, hipsOffset } = sampled;

    const thinkingClip = clips.get("thinking");
    if (thinkingClip && thinkingWeight > 0) {
      const thinkingPose = {
        ...pose,
        ...sampleRetargetedClip(thinkingClip, thinkingTime, true),
      };
      pose = blendPose(pose, thinkingPose, thinkingWeight);
      const thinkingHips = sampleHipsPosition(thinkingClip, thinkingTime, true);
      if (thinkingHips) {
        hipsOffset = lerpVec3(hipsOffset, thinkingHips, thinkingWeight);
      }
    }

    if (inspecting) {
      if (thinkingClip && thinkingWeight <= 0) {
        pose = { ...pose, ...sampleRetargetedClip(thinkingClip, clock, true) };
        const thinkingHips = sampleHipsPosition(thinkingClip, clock, true);
        if (thinkingHips) hipsOffset = thinkingHips;
      }
      pose = applyInspection(pose);
    }

    if (gesture) {
      gestureTime += safeDelta;
      const gestureClip = gesture === "wave" ? clips.get("wave") : undefined;
      const gestureDuration = Math.max(gestureClip?.duration ?? GESTURE_SECONDS, Number.EPSILON);
      const progress = gestureTime / gestureDuration;
      if (progress >= 1) {
        gesture = null;
      } else if (gestureClip) {
        pose = { ...pose, ...sampleRetargetedClip(gestureClip, gestureTime, false) };
        const gestureHips = sampleHipsPosition(gestureClip, gestureTime, false);
        if (gestureHips) hipsOffset = gestureHips;
      } else {
        pose = applyGesture(pose, gesture, progress);
      }
    }

    lastApplied = pose;
    upperBodyDrivenByClip = UPPER_BODY_CLIP_BONES.some((bone) => Boolean(pose[bone]));

    const humanoid = vrm?.humanoid;
    if (!humanoid) return;

    for (const bone of CONTROLLED_BONES) {
      const angles = pose[bone];
      if (!angles) continue;
      const node = humanoid.getNormalizedBoneNode(bone);
      if (!node) continue;
      node.rotation.x = angles[0];
      node.rotation.y = angles[1];
      node.rotation.z = angles[2];
    }

    // Vị trí trọng tâm hông: nếu đang ở chế độ clip (hoặc có hipsOffset từ clip) thì áp hipsOffset lên rest;
    // nếu không có clip thì giữ nhịp nhấp nhô trọng tâm thủ tục 2x theo chu kỳ bước.
    const hipsNode = humanoid.getNormalizedBoneNode("hips");
    const hasClipHipsOffset = hipsOffset[0] !== 0 || hipsOffset[1] !== 0 || hipsOffset[2] !== 0;
    if (hipsNode?.position) {
      if (hasActiveLocomotionClip() || hasClipHipsOffset) {
        const rest = ensureHipsRestPosition(vrm, hipsNode);
        hipsNode.position.set(
          rest[0] + hipsOffset[0],
          rest[1] + hipsOffset[1],
          rest[2] + hipsOffset[2],
        );
      } else {
        const rest = ensureHipsRestPosition(vrm, hipsNode);
        const isLocomotion = state === "walk" || state === "run";
        const motionEnvelope = smoothstep01(motionWeight);
        if (isLocomotion) {
          const pelvisBob = -Math.abs(Math.sin(stridePhase * 2)) * (state === "run" ? 0.035 : 0.02) * motionEnvelope;
          hipsNode.position.set(rest[0], rest[1] + pelvisBob, rest[2]);
        } else {
          hipsNode.position.set(rest[0], rest[1], rest[2]);
        }
      }
    }

    applyFootPlant(vrm, safeDelta, hipsOffset);
  }

  function reset() {
    state = "idle";
    previousState = "idle";
    crossfade = 1;
    clock = 0;
    gaitPhase = 0;
    prevGaitPhase = 0;
    locomotionAlpha = 1;
    stridePhase = 0;
    stateTime = 0;
    previousStateTime = 0;
    motionWeight = 1;
    drivenByFixedStep = false;
    strideScale = 1;
    prevBlendWeights = computeBlendspaceWeights(0);
    lastBlendWeights = computeBlendspaceWeights(0);
    gesture = null;
    gestureTime = 0;
    inspecting = false;
    thinking = false;
    thinkingWeight = 0;
    thinkingTime = 0;
    footPlantIk.reset();
    footPlantVrm = null;
    hipsRestPosition = null;
    lastApplied = {};
    upperBodyDrivenByClip = false;
  }

  return {
    setState,
    setMotionWeight,
    updateLocomotionStep,
    setLocomotionAlpha,
    setStrideScale,
    getStrideScale: () => strideScale,
    getMotionWeight: () => motionWeight,
    getStridePhase: () => stridePhase,
    getGaitPhase: () => gaitPhase,
    getRenderGaitPhase,
    getBlendspaceWeights: () => ({ ...lastBlendWeights }),
    getClipPhaseOffset: (s) => (s === "walk" ? walkPhaseOffset : runPhaseOffset),
    getThinkingWeight: () => thinkingWeight,
    get motionWeight() {
      return motionWeight;
    },
    get stridePhase() {
      return stridePhase;
    },
    get thinkingWeight() {
      return thinkingWeight;
    },
    getState: () => state,
    playGesture,
    setInspecting: (active) => { inspecting = active; },
    setThinking,
    update,
    registerClip,
    hasClip: (s) => clips.has(s),
    isUpperBodyDrivenByClip: () => upperBodyDrivenByClip,
    debugPose: () => lastApplied,
    reset,
  };
}
