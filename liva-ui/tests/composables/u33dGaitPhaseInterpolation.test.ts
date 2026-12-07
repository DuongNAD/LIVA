import { describe, it, expect } from "vitest";
import {
  captureFixedStepAlpha,
  createFixedLocomotionStepper,
  FIXED_STEP_SECONDS,
} from "../../src/composables/fixedLocomotionStep";
import { useAvatarLocomotion } from "../../src/composables/useAvatarLocomotion";
import {
  computeBlendspaceWeights,
  interpolateGaitPhase,
  RUN_SPEED,
  STRIDE_LENGTH,
  useAvatarAnimation,
} from "../../src/composables/useAvatarAnimation";
import type { RetargetedClip } from "../../src/composables/mixamoRetarget";
import { computeStrideMismatchPx } from "../../src/composables/footPlantIK";

function shortestPhaseDelta(prev: number, next: number): number {
  let d = next - prev;
  if (d < -0.5) d += 1;
  else if (d > 0.5) d -= 1;
  return d;
}

/**
 * Mô phỏng đầy đủ 20 giây (`idle 2s → walk 6s → run 6s qua lại → stop 6s`)
 * trên tần số `fps` theo đúng đường Worker (truyền `stepped.alpha` trực tiếp)
 * hoặc đường dự phòng (`captureFixedStepAlpha` bọc quanh `stepper.advance`, giống `use3DModel.ts`).
 */
function simulate20sAtHz(fps: number, mode: "worker" | "fallback") {
  const dt = 1 / fps;
  const totalFrames = Math.round(20 * fps);
  const loco = useAvatarLocomotion({ start: { x: 0.1, y: 1.0 } });
  const anim = useAvatarAnimation();
  const stepper = createFixedLocomotionStepper((fixedDelta) => {
    const snap = loco.update(fixedDelta);
    anim.updateLocomotionStep?.(snap.stepDistance, snap.speed, snap.airborne, fixedDelta);
    return snap;
  }, loco.snapshot());

  // Đăng ký clip `run` tuyến tính theo thời gian để kiểm tra trực tiếp tư thế xương khi vẽ
  const linearRunClip: RetargetedClip = {
    duration: 1.0,
    tracks: {
      leftUpperLeg: {
        times: [0, 0.25, 0.5, 0.75, 1.0],
        values: [0, 0, 0, -0.5, 0, 0, -1.0, 0, 0, -0.5, 0, 0, 0, 0, 0],
      },
    },
  };
  anim.registerClip("run", linearRunClip);

  let walkStarted = false;
  let runLeg1 = false;
  let runLeg2 = false;
  let runLeg3 = false;
  let stopped = false;

  let prevInterpX = 0.1;
  let prevFacing = loco.snapshot().facing;
  let prevRenderPhase = anim.getRenderGaitPhase?.() ?? 0;
  let maxSteadyPhaseErr = 0;
  let maxSteadyMismatchPx960 = 0;
  let maxAllMovingMismatchPx960 = 0;
  let maxAllMovingDebug = "";
  let steadyRunFrames = 0;
  let steadyRunPhaseDeltas: number[] = [];

  for (let frame = 1; frame <= totalFrames; frame++) {
    const t = frame * dt;
    if (!walkStarted && t >= 2.0 - 1e-9) {
      walkStarted = true;
      loco.moveTo(0.65, 1.0, { run: false });
    }
    if (!runLeg1 && t >= 8.0 - 1e-9) {
      runLeg1 = true;
      loco.moveTo(0.94, 1.0, { run: true });
    }
    if (!runLeg2 && t >= 9.4 - 1e-9) {
      runLeg2 = true;
      loco.moveTo(0.1, 1.0, { run: true });
    }
    if (!runLeg3 && t >= 12.8 - 1e-9) {
      runLeg3 = true;
      loco.moveTo(0.45, 1.0, { run: true });
    }
    if (!stopped && t >= 14.0 - 1e-9) {
      stopped = true;
      loco.stop();
    }

    let stepped!: ReturnType<typeof stepper.advance>;
    if (mode === "worker") {
      stepped = stepper.advance(dt);
      anim.setLocomotionAlpha?.(stepped.alpha);
    } else {
      captureFixedStepAlpha(
        () => {
          stepped = stepper.advance(dt);
        },
        (alpha) => anim.setLocomotionAlpha?.(alpha),
      );
    }

    anim.update(null, dt);
    const curInterpX = stepped.interpolated.x;
    const curRenderPhase = anim.getRenderGaitPhase?.() ?? anim.getGaitPhase?.() ?? 0;

    const renderedDist = Math.abs(curInterpX - prevInterpX);
    const phaseDelta = shortestPhaseDelta(prevRenderPhase, curRenderPhase);
    const snap = stepped.latest;
    const weights = computeBlendspaceWeights(snap.speed, anim.getStrideScale?.() ?? 1);

    const isDirectionReversal = snap.facing !== prevFacing;
    if (
      !isDirectionReversal &&
      !snap.airborne &&
      snap.speed > 1e-4 &&
      weights.effectiveStride > 0 &&
      renderedDist > 1e-6
    ) {
      const mismatchPx = computeStrideMismatchPx(
        renderedDist,
        Math.max(0, phaseDelta),
        weights.effectiveStride,
        960,
      );
      if (mismatchPx > maxAllMovingMismatchPx960) {
        maxAllMovingMismatchPx960 = mismatchPx;
        maxAllMovingDebug = `fps=${fps} mode=${mode} frame=${frame} t=${t.toFixed(4)} steps=${stepped.steps} alpha=${stepped.alpha.toFixed(3)} dist=${renderedDist.toFixed(6)} phaseD=${phaseDelta.toFixed(6)} speed=${snap.speed.toFixed(4)} facing=${snap.facing} prevX=${prevInterpX.toFixed(5)} curX=${curInterpX.toFixed(5)} stride=${weights.effectiveStride.toFixed(5)}`;
      }

      // Giai đoạn chạy đều tốc độ ổn định (không đổi hướng, không tăng/giảm tốc)
      const isSteadyRun =
        t > 9.8 &&
        t < 12.4 &&
        Math.abs(snap.speed - RUN_SPEED) < 1e-4 &&
        Math.abs(curInterpX - prevInterpX) > 1e-5;
      if (isSteadyRun) {
        const expectedPhaseDelta = renderedDist / STRIDE_LENGTH.run;
        const phaseErr = Math.abs(phaseDelta - expectedPhaseDelta);
        if (phaseErr > maxSteadyPhaseErr) maxSteadyPhaseErr = phaseErr;
        if (mismatchPx > maxSteadyMismatchPx960) maxSteadyMismatchPx960 = mismatchPx;
        steadyRunFrames += 1;
        steadyRunPhaseDeltas.push(phaseDelta);
      }
    }

    prevInterpX = curInterpX;
    prevFacing = snap.facing;
    prevRenderPhase = curRenderPhase;
  }

  return {
    finalX: stepper.getLatest().x,
    finalGaitPhase: anim.getGaitPhase?.() ?? 0,
    steadyRunFrames,
    maxSteadyPhaseErr,
    maxSteadyMismatchPx960,
    maxAllMovingMismatchPx960,
    maxAllMovingDebug,
    steadyRunPhaseDeltas,
  };
}

describe("U33d — Nội suy pha bước chân theo alpha (D59 / QD-U33D)", () => {
  it("interpolateGaitPhase xử lý quay vòng 0.98 → 0.02 tiến về phía trước, không đi lùi", () => {
    expect(interpolateGaitPhase(0.98, 0.02, 0)).toBeCloseTo(0.98, 10);
    expect(interpolateGaitPhase(0.98, 0.02, 0.25)).toBeCloseTo(0.99, 10);
    expect(interpolateGaitPhase(0.98, 0.02, 0.5)).toBeCloseTo(0.0, 10);
    expect(interpolateGaitPhase(0.98, 0.02, 0.75)).toBeCloseTo(0.01, 10);
    expect(interpolateGaitPhase(0.98, 0.02, 1)).toBeCloseTo(0.02, 10);

    // Pha bình thường không quay vòng
    expect(interpolateGaitPhase(0.2, 0.24, 0.5)).toBeCloseTo(0.22, 10);
    // Đứng yên (prev === curr) bất biến theo alpha
    expect(interpolateGaitPhase(0.42, 0.42, 0.37)).toBeCloseTo(0.42, 10);
    // Kẹp alpha ngoài biên & NaN an toàn
    expect(interpolateGaitPhase(0.1, 0.2, -0.5)).toBeCloseTo(0.1, 10);
    expect(interpolateGaitPhase(0.1, 0.2, 1.5)).toBeCloseTo(0.2, 10);
    expect(interpolateGaitPhase(0.1, 0.2, Number.NaN)).toBeCloseTo(0.2, 10);
  });

  it("mô phỏng 20 giây ở 75, 100, 120, 144 Hz: bước tiến pha vẽ khớp chặt avatarScreenX trên cả đường Worker và dự phòng", () => {
    for (const mode of ["worker", "fallback"] as const) {
      for (const fps of [75, 100, 120, 144]) {
        const res = simulate20sAtHz(fps, mode);
        expect(res.steadyRunFrames).toBeGreaterThan(fps * 2);

        // Sai số giữa bước tiến pha vẽ và quãng đường `avatarScreenX` trên đoạn chạy đều phải gần 0
        expect(res.maxSteadyPhaseErr).toBeLessThan(1e-5);
        expect(res.maxSteadyMismatchPx960).toBeLessThan(0.05);

        // Ngay cả trong đoạn tăng/giảm tốc, lệch phải nhỏ hơn rất nhiều so với ngưỡng 2 px/khung
        expect(res.maxAllMovingMismatchPx960, res.maxAllMovingDebug).toBeLessThan(0.5);

        // Bước tiến pha mỗi khung khi chạy đều phải đồng đều (không còn cú nhảy 2× ở khung thứ 5 trên 100 Hz)
        const expectedPerFrame = (RUN_SPEED / fps) / STRIDE_LENGTH.run;
        for (const d of res.steadyRunPhaseDeltas) {
          expect(Math.abs(d - expectedPerFrame)).toBeLessThan(1e-5);
        }
      }
    }
  });

  it("tần số 120 Hz: bước tiến pha vẽ khớp tuyệt đối với avatarScreenX (bằng chứng NC tách biệt với 100 Hz)", () => {
    const res120 = simulate20sAtHz(120, "worker");
    expect(res120.steadyRunFrames).toBeGreaterThan(240);
    expect(res120.maxSteadyPhaseErr).toBeLessThan(1e-5);
    expect(res120.maxSteadyMismatchPx960).toBeLessThan(0.05);
  });

  it("tần số 100 Hz (lỗi C52): loại bỏ hoàn toàn nhịp phách 2 bước ở khung thứ 5 và giữ stridePhase đồng bộ", () => {
    const res100Worker = simulate20sAtHz(100, "worker");
    const res100Fallback = simulate20sAtHz(100, "fallback");

    expect(res100Worker.maxSteadyPhaseErr).toBeLessThan(1e-5);
    expect(res100Worker.maxSteadyMismatchPx960).toBeLessThan(0.05);
    expect(res100Fallback.maxSteadyPhaseErr).toBeLessThan(1e-5);
    expect(res100Fallback.maxSteadyMismatchPx960).toBeLessThan(0.05);

    // Kiểm trực tiếp bước xương trong `debugPose()` trên clip chạy tại 100 Hz không nhảy gấp đôi
    const anim = useAvatarAnimation();
    const clip: RetargetedClip = {
      duration: 1.0,
      tracks: {
        leftUpperLeg: {
          times: [0, 0.5, 1.0],
          values: [0, 0, 0, -1.0, 0, 0, 0, 0, 0],
        },
      },
    };
    anim.registerClip("run", clip);

    const loco = useAvatarLocomotion({ start: { x: 0.1, y: 1.0 } });
    loco.moveTo(0.95, 1.0, { run: true });
    const stepper = createFixedLocomotionStepper((fixedDelta) => {
      const snap = loco.update(fixedDelta);
      anim.updateLocomotionStep?.(snap.stepDistance, snap.speed, snap.airborne, fixedDelta);
      return snap;
    }, loco.snapshot());

    // Chạy ấm qua giai đoạn tăng tốc
    for (let i = 0; i < 40; i++) {
      const s = stepper.advance(1 / 100);
      anim.setLocomotionAlpha?.(s.alpha);
      anim.update(null, 1 / 100);
    }

    // Đo 15 khung liên tiếp @ 100 Hz (gồm 3 khung 2-step) trên đoạn tuyến tính không chạm cực trị
    const renderPhases: number[] = [];
    const stridePhases: number[] = [];
    for (let i = 0; i < 15; i++) {
      const s = stepper.advance(1 / 100);
      anim.setLocomotionAlpha?.(s.alpha);
      anim.update(null, 1 / 100);
      renderPhases.push(anim.getRenderGaitPhase?.() ?? 0);
      stridePhases.push(anim.getStridePhase());
    }

    const deltas = renderPhases.slice(1).map((p, i) => shortestPhaseDelta(renderPhases[i]!, p));
    const minDelta = Math.min(...deltas);
    const maxDelta = Math.max(...deltas);
    // Trước U33d: maxDelta / minDelta = 2.0 (khung thứ 5 nhảy 2 bước); sau U33d: = 1.0
    expect(maxDelta / minDelta).toBeLessThan(1.01);

    // `getStridePhase()` cũng khớp `renderPhase * 2π` cho lớp thân trên (`updateLocomotionUpperBody`)
    for (let i = 0; i < renderPhases.length; i++) {
      expect(stridePhases[i]).toBeCloseTo(renderPhases[i]! * Math.PI * 2, 10);
    }
  });

  it("không làm hỏng điều kiện 4 của U33: vị trí kết thúc và gaitPhase ở 20 giây vẫn khớp tuyệt đối giữa 30 / 60 / 120 Hz", () => {
    const r30 = simulate20sAtHz(30, "worker");
    const r60 = simulate20sAtHz(60, "worker");
    const r120 = simulate20sAtHz(120, "worker");

    expect(Math.abs(r30.finalX - r120.finalX)).toBeLessThan(1e-9);
    expect(Math.abs(r60.finalX - r120.finalX)).toBeLessThan(1e-9);
    expect(Math.abs(r30.finalGaitPhase - r120.finalGaitPhase)).toBeLessThan(1e-9);
    expect(Math.abs(r60.finalGaitPhase - r120.finalGaitPhase)).toBeLessThan(1e-9);
  });

  it("captureFixedStepAlpha khôi phục sạch bộ lắng nghe lồng nhau, khi gặp lỗi, và khi snapTo", () => {
    const outerAlphas: number[] = [];
    const innerAlphas: number[] = [];
    const stepper = createFixedLocomotionStepper(
      (dt) => ({ x: dt, y: 1, stepDistance: dt }),
      { x: 0, y: 1, stepDistance: 0 },
    );

    captureFixedStepAlpha(
      () => {
        stepper.advance(FIXED_STEP_SECONDS * 1.25);
        expect(() =>
          captureFixedStepAlpha(
            () => {
              stepper.advance(FIXED_STEP_SECONDS * 0.5);
              throw new Error("boom");
            },
            (a) => innerAlphas.push(a),
          ),
        ).toThrow("boom");
        stepper.snapTo({ x: 0.5, y: 1, stepDistance: 0 });
      },
      (a) => outerAlphas.push(a),
    );

    expect(innerAlphas).toHaveLength(1);
    expect(innerAlphas[0]).toBeCloseTo(0.75, 6);
    expect(outerAlphas).toHaveLength(2);
    expect(outerAlphas[0]).toBeCloseTo(0.25, 6);
    expect(outerAlphas[1]).toBe(1);
  });
});
