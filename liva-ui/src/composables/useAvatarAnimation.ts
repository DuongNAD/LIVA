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
  sampleRetargetedClip,
  type RetargetedClip,
  CONTROLLED_BONES,
  type ControlledBone,
  type Euler3,
  type Pose,
} from "./mixamoRetarget";
import { FootPlantIK, type LocomotionState } from "./footPlantIK";

export type { LocomotionState };

export type GestureName = "wave" | "nod" | "shake";

export type AvatarClipState = LocomotionState | "wave" | "thinking";

/** Các xương mà lớp này điều khiển. Cố tình không có spine/head/neck. */
export {
  CONTROLLED_BONES,
  type ControlledBone,
  type Euler3,
  type Pose,
};

/** Tần số bước mỗi giây cho từng trạng thái */
export const STRIDE_HZ: Record<LocomotionState, number> = {
  idle: 0,
  walk: 1.05,
  run: 1.9,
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
  run: RUN_SPEED / 1.9,
  jump: 0,
  dangle: 0,
};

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
 * Tính trọng số blendspace 1D và độ dài bước hiệu dụng theo vận tốc thực `speed`.
 */
export function computeBlendspaceWeights(speed: number): BlendspaceWeights {
  const safeSpeed = Number.isFinite(speed) && speed > 0 ? speed : 0;
  const walkWeight = safeSpeed <= WALK_SPEED ? smoothstep01(safeSpeed / WALK_SPEED) : 1;
  const runWeight = safeSpeed <= WALK_SPEED
    ? 0
    : smoothstep01((safeSpeed - WALK_SPEED) / (RUN_SPEED - WALK_SPEED));

  const effectiveStride = lerp(STRIDE_LENGTH.walk, STRIDE_LENGTH.run, runWeight);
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
  getMotionWeight: () => number;
  getStridePhase: () => number;
  getGaitPhase?: () => number;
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

function poseDangle(t: number): Pose {
  const legFlutter = Math.sin(t * 3.6) * 0.08;
  const legFlutterAlt = Math.sin(t * 3.6 + Math.PI) * 0.08;
  const armWiggle = Math.sin(t * 4.2) * 0.06;
  const bodySway = Math.sin(t * 1.8) * 0.03;

  return {
    hips: [-0.2, 0, bodySway],
    leftUpperLeg: [-0.42 + legFlutter, 0, 0.04],
    rightUpperLeg: [-0.42 + legFlutterAlt, 0, -0.04],
    leftLowerLeg: [0.78 + legFlutter * 0.5, 0, 0],
    rightLowerLeg: [0.78 + legFlutterAlt * 0.5, 0, 0],
    leftFoot: [-0.38, 0, 0],
    rightFoot: [-0.38, 0, 0],
    leftUpperArm: [-0.38 + armWiggle, 0, -0.65],
    rightUpperArm: [-0.38 - armWiggle, 0, 0.65],
    leftLowerArm: [-0.48, 0, -0.42],
    rightLowerArm: [-0.48, 0, 0.42],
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
  let stridePhase = 0;
  let stateTime = 0;
  let previousStateTime = 0;
  let motionWeight = 1;

  let drivenByFixedStep = false;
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
  const clips = new Map<AvatarClipState, RetargetedClip>();
  const footPlantIk = new FootPlantIK();
  let footPlantVrm: VRM | null = null;
  let hipsRestPosition: readonly [number, number, number] | null = null;

  function setState(next: LocomotionState) {
    drivenByFixedStep = false;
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

  function updateLocomotionStep(
    stepDistance: number,
    speed: number,
    airborne: boolean,
  ) {
    drivenByFixedStep = true;
    const safeStep = Number.isFinite(stepDistance) && stepDistance > 0 ? stepDistance : 0;
    const safeSpeed = Number.isFinite(speed) && speed > 0 ? speed : 0;
    const weights = computeBlendspaceWeights(safeSpeed);
    lastBlendWeights = weights;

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

  function applyFootPlant(vrm: VRM, delta: number) {
    const humanoid = vrm.humanoid;
    const scene = vrm.scene;

    if (!footPlantEnabled()) {
      footPlantIk.reset();
      if (footPlantVrm === vrm && hipsRestPosition && state !== "walk" && state !== "run") {
        humanoid?.getNormalizedBoneNode("hips")?.position.set(...hipsRestPosition);
      }
      return;
    }

    if (!humanoid || !scene || !hasActiveLocomotionClip() || (state !== "walk" && state !== "run")) {
      footPlantIk.reset();
      if (footPlantVrm === vrm && hipsRestPosition && state !== "walk" && state !== "run") {
        humanoid?.getNormalizedBoneNode("hips")?.position.set(...hipsRestPosition);
      }
      return;
    }
    const hips = humanoid.getNormalizedBoneNode("hips");
    const leftFoot = humanoid.getNormalizedBoneNode("leftFoot");
    const rightFoot = humanoid.getNormalizedBoneNode("rightFoot");
    if (!hips?.parent || !leftFoot || !rightFoot) return;

    if (footPlantVrm !== vrm || !hipsRestPosition) {
      footPlantVrm = vrm;
      hipsRestPosition = [hips.position.x, hips.position.y, hips.position.z];
      footPlantIk.reset();
    }
    hips.position.set(...hipsRestPosition);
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
      hipsRestPosition[0] + correctedLocal.x,
      hipsRestPosition[1] + correctedLocal.y,
      hipsRestPosition[2] + correctedLocal.z,
    );
  }

  function sampleClipAtPhase(clipState: "walk" | "run"): Pose {
    const intensity = clipState === "run" ? 1 : 0.72;
    const procedural = poseStride(stridePhase, intensity);
    const clip = clips.get(clipState);
    if (!clip || clip.duration <= 0) return procedural;
    const offset = clipState === "walk" ? walkPhaseOffset : runPhaseOffset;
    const syncedTime = ((gaitPhase + offset) % 1) * clip.duration;
    return { ...procedural, ...sampleRetargetedClip(clip, syncedTime, true) };
  }

  function sampleIdlePose(time: number): Pose {
    const procedural = poseIdle(clock);
    const clip = clips.get("idle");
    if (!clip) return procedural;
    return { ...procedural, ...sampleRetargetedClip(clip, time, true) };
  }

  function evaluateGroundBlendspace(weights: BlendspaceWeights, idleTime: number): Pose {
    if (weights.runWeight > 0) {
      const runPose = sampleClipAtPhase("run");
      if (weights.runWeight >= 1) return runPose;
      const walkPose = sampleClipAtPhase("walk");
      return blendPose(walkPose, runPose, weights.runWeight);
    }

    const idlePose = sampleIdlePose(idleTime);
    if (weights.walkWeight <= 0) return idlePose;
    const walkPose = sampleClipAtPhase("walk");
    if (weights.walkWeight >= 1) return walkPose;
    return blendPose(idlePose, walkPose, weights.walkWeight);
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
      lastBlendWeights = computeBlendspaceWeights(currentSpeed);

      if (activeStrideLength > 0 && currentSpeed > 0 && safeDelta > 0) {
        const deltaDistance = currentSpeed * safeDelta;
        gaitPhase = (gaitPhase + deltaDistance / activeStrideLength) % 1;
        stridePhase = gaitPhase * Math.PI * 2;
      }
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

    const legacyPoseForState = (poseState: LocomotionState, time: number): Pose => {
      const procedural = basePose(poseState, clock, stridePhase, motionWeight);
      const clip = clips.get(poseState);
      if (!clip) return procedural;
      return { ...procedural, ...sampleRetargetedClip(clip, time, poseState !== "jump") };
    };

    let pose: Pose;
    if (!useBlendspace) {
      const target = legacyPoseForState(state, stateTime);
      pose = crossfade >= 1
        ? target
        : blendPose(legacyPoseForState(previousState, previousStateTime), target, crossfade);
    } else if (drivenByFixedStep && isGroundState(state)) {
      const groundPose = evaluateGroundBlendspace(lastBlendWeights, clock);
      if (crossfade < 1 && !isGroundState(previousState)) {
        pose = blendPose(legacyPoseForState(previousState, previousStateTime), groundPose, crossfade);
      } else {
        pose = groundPose;
      }
    } else {
      const phaseSyncedPose = (poseState: LocomotionState, time: number): Pose => {
        if (poseState === "walk" || poseState === "run") {
          const speedForState = LOCOMOTION_SPEED[poseState] * motionWeight;
          const weights = computeBlendspaceWeights(speedForState);
          if (poseState === "walk") {
            const walkPose = sampleClipAtPhase("walk");
            return weights.walkWeight >= 1
              ? walkPose
              : blendPose(sampleIdlePose(time), walkPose, weights.walkWeight);
          }
          return evaluateGroundBlendspace(weights, time);
        }
        if (poseState === "idle") {
          return sampleIdlePose(time);
        }
        return legacyPoseForState(poseState, time);
      };

      const target = phaseSyncedPose(state, stateTime);
      pose = crossfade >= 1
        ? target
        : blendPose(phaseSyncedPose(previousState, previousStateTime), target, crossfade);
    }

    const thinkingClip = clips.get("thinking");
    if (thinkingClip && thinkingWeight > 0) {
      const thinkingPose = {
        ...pose,
        ...sampleRetargetedClip(thinkingClip, thinkingTime, true),
      };
      pose = blendPose(pose, thinkingPose, thinkingWeight);
    }

    if (inspecting) {
      if (thinkingClip && thinkingWeight <= 0) {
        pose = { ...pose, ...sampleRetargetedClip(thinkingClip, clock, true) };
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
      } else {
        pose = applyGesture(pose, gesture, progress);
      }
    }

    lastApplied = pose;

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

    // Procedural pelvis vertical bobbing (nhấp nhô trọng tâm 2x theo chu kỳ bước)
    const hipsNode = humanoid.getNormalizedBoneNode("hips");
    if (hipsNode?.position && !hasActiveLocomotionClip()) {
      if (footPlantVrm !== vrm || !hipsRestPosition) {
        footPlantVrm = vrm;
        hipsRestPosition = [hipsNode.position.x, hipsNode.position.y, hipsNode.position.z];
      }
      const isLocomotion = state === "walk" || state === "run";
      const motionEnvelope = smoothstep01(motionWeight);
      if (isLocomotion && hipsRestPosition) {
        const pelvisBob = -Math.abs(Math.sin(stridePhase * 2)) * (state === "run" ? 0.035 : 0.02) * motionEnvelope;
        hipsNode.position.y = hipsRestPosition[1] + pelvisBob;
      } else if (hipsRestPosition) {
        hipsNode.position.y = hipsRestPosition[1];
      }
    }

    applyFootPlant(vrm, safeDelta);
  }

  function reset() {
    state = "idle";
    previousState = "idle";
    crossfade = 1;
    clock = 0;
    gaitPhase = 0;
    stridePhase = 0;
    stateTime = 0;
    previousStateTime = 0;
    motionWeight = 1;
    drivenByFixedStep = false;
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
  }

  return {
    setState,
    setMotionWeight,
    updateLocomotionStep,
    getMotionWeight: () => motionWeight,
    getStridePhase: () => stridePhase,
    getGaitPhase: () => gaitPhase,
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
    debugPose: () => lastApplied,
    reset,
  };
}
