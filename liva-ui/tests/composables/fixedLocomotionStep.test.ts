import { describe, it, expect } from "vitest";
import {
  createFixedLocomotionStepper,
  FIXED_STEP_SECONDS,
  MAX_FRAME_DELTA,
  MAX_SUB_STEPS,
} from "../../src/composables/fixedLocomotionStep";
import { useAvatarLocomotion } from "../../src/composables/useAvatarLocomotion";
import {
  useAvatarAnimation,
  computeBlendspaceWeights,
} from "../../src/composables/useAvatarAnimation";
import { computeStrideMismatchPx } from "../../src/composables/footPlantIK";

/**
 * Harness tất định 20 giây theo tiêu chí U33:
 * `idle 2s → walk 6s (x: 0.10 → 0.65) → run 6s (→ 0.94) → stop 6s`.
 */
function run20sScenario(fps: number) {
  const dt = 1 / fps;
  const totalFrames = Math.round(20 * fps);
  const loco = useAvatarLocomotion({ start: { x: 0.1, y: 1.0 } });
  const anim = useAvatarAnimation();
  const stepper = createFixedLocomotionStepper((fixedDelta) => {
    const snap = loco.update(fixedDelta);
    anim.updateLocomotionStep?.(snap.stepDistance, snap.speed, snap.airborne, fixedDelta);
    return snap;
  }, loco.snapshot());

  let snapAt8s = { x: 0, y: 0, gaitPhase: 0 };
  let snapAt14s = { x: 0, y: 0, gaitPhase: 0 };
  let maxFootSlidePx = 0;

  let walkStarted = false;
  let runStarted = false;
  let stopped = false;

  for (let frame = 1; frame <= totalFrames; frame++) {
    const t = frame * dt;
    if (!walkStarted && t >= 2.0 - 1e-9) {
      walkStarted = true;
      loco.moveTo(0.65, 1.0, { run: false });
    }
    if (!runStarted && t >= 8.0 - 1e-9) {
      runStarted = true;
      snapAt8s = {
        x: stepper.getLatest().x,
        y: stepper.getLatest().y,
        gaitPhase: anim.getGaitPhase?.() ?? 0,
      };
      loco.moveTo(0.94, 1.0, { run: true });
    }
    if (!stopped && t >= 14.0 - 1e-9) {
      stopped = true;
      snapAt14s = {
        x: stepper.getLatest().x,
        y: stepper.getLatest().y,
        gaitPhase: anim.getGaitPhase?.() ?? 0,
      };
      loco.stop();
    }

    const phaseBefore = anim.getGaitPhase?.() ?? 0;
    const stepped = stepper.advance(dt);
    anim.update(null, dt);
    const phaseAfter = anim.getGaitPhase?.() ?? 0;

    if (stepped.totalDistance > 0) {
      const phaseDelta = ((phaseAfter - phaseBefore) % 1 + 1) % 1;
      const weights = computeBlendspaceWeights(stepped.latest.speed);
      const slidePx = computeStrideMismatchPx(
        stepped.totalDistance,
        phaseDelta,
        weights.effectiveStride,
        1920,
      );
      if (slidePx > maxFootSlidePx) maxFootSlidePx = slidePx;
    }
  }

  return {
    at8s: snapAt8s,
    at14s: snapAt14s,
    at20s: {
      x: stepper.getLatest().x,
      y: stepper.getLatest().y,
      gaitPhase: anim.getGaitPhase?.() ?? 0,
    },
    maxFootSlidePx,
  };
}

describe("fixedLocomotionStep — Bộ chạy bước cố định 120 Hz (U33)", () => {
  it("xuất đúng hằng số 1/120 s, trần MAX_FRAME_DELTA = 0.05 s và MAX_SUB_STEPS = 6", () => {
    expect(FIXED_STEP_SECONDS).toBeCloseTo(1 / 120, 12);
    expect(MAX_FRAME_DELTA).toBe(0.05);
    expect(MAX_SUB_STEPS).toBe(6);
  });

  it("kịch bản 20 giây (idle 2s → walk 6s → run 6s → stop 6s) khớp tuyệt đối giữa 30 / 60 / 120 Hz và trượt chân < 2 px/khung", () => {
    const r30 = run20sScenario(30);
    const r60 = run20sScenario(60);
    const r120 = run20sScenario(120);

    // Mốc 8s (đang đi bộ)
    expect(Math.abs(r30.at8s.x - r120.at8s.x)).toBeLessThan(1e-5);
    expect(Math.abs(r60.at8s.x - r120.at8s.x)).toBeLessThan(1e-5);
    expect(Math.abs(r30.at8s.gaitPhase - r120.at8s.gaitPhase)).toBeLessThan(1e-5);
    expect(Math.abs(r60.at8s.gaitPhase - r120.at8s.gaitPhase)).toBeLessThan(1e-5);

    // Mốc 14s (sau chặng chạy)
    expect(Math.abs(r30.at14s.x - r120.at14s.x)).toBeLessThan(1e-5);
    expect(Math.abs(r60.at14s.x - r120.at14s.x)).toBeLessThan(1e-5);
    expect(Math.abs(r30.at14s.gaitPhase - r120.at14s.gaitPhase)).toBeLessThan(1e-5);
    expect(Math.abs(r60.at14s.gaitPhase - r120.at14s.gaitPhase)).toBeLessThan(1e-5);

    // Mốc 20s (dừng hẳn)
    expect(Math.abs(r30.at20s.x - r120.at20s.x)).toBeLessThan(1e-5);
    expect(Math.abs(r60.at20s.x - r120.at20s.x)).toBeLessThan(1e-5);

    // Độ trượt chân quy ra màn hình 1920 px phải < 2 px/khung (tiêu chí U33)
    expect(r30.maxFootSlidePx).toBeLessThan(2.0);
    expect(r60.maxFootSlidePx).toBeLessThan(2.0);
    expect(r120.maxFootSlidePx).toBeLessThan(2.0);
  });

  it("nội suy mượt theo alpha trên tần số không chia chẵn (75 Hz & 144 Hz) không nhảy lùi", () => {
    for (const fps of [75, 144]) {
      const loco = useAvatarLocomotion({ start: { x: 0.1, y: 1.0 } });
      loco.moveTo(0.85, 1.0, { run: false });
      const stepper = createFixedLocomotionStepper(
        (dt) => loco.update(dt),
        loco.snapshot(),
      );

      let prevInterpX = 0.1;
      let sawNonZeroAlpha = false;
      for (let i = 0; i < fps * 2; i++) {
        const res = stepper.advance(1 / fps);
        if (res.alpha > 0.05 && res.alpha < 0.95) sawNonZeroAlpha = true;
        expect(res.interpolated.x).toBeGreaterThanOrEqual(prevInterpX - 1e-9);
        prevInterpX = res.interpolated.x;
      }
      expect(sawNonZeroAlpha).toBe(true);
      expect(prevInterpX).toBeGreaterThan(0.2);
    }
  });

  it("chặn spiral-of-death với MAX_FRAME_DELTA = 0.05 và MAX_SUB_STEPS = 6, đồng thời snapTo xoá tích luỹ", () => {
    let calls = 0;
    const stepper = createFixedLocomotionStepper(
      (dt) => {
        calls += 1;
        return { x: 0.1 + calls * dt, y: 1.0, stepDistance: dt };
      },
      { x: 0.1, y: 1.0, stepDistance: 0 },
    );

    // Khung hình bị treo 2 giây: bị kẹp ở MAX_FRAME_DELTA (0.05 s) → tối đa 6 bước
    const res = stepper.advance(2.0);
    expect(res.steps).toBeLessThanOrEqual(MAX_SUB_STEPS);
    expect(res.steps).toBe(6);

    // Bỏ qua delta <= 0 hoặc NaN
    const beforeCalls = calls;
    stepper.advance(0);
    stepper.advance(-0.5);
    stepper.advance(Number.NaN);
    expect(calls).toBe(beforeCalls);

    // snapTo xoá accumulator và đặt vị trí ngay lập tức
    stepper.advance(0.004);
    expect(stepper.getAccumulator()).toBeGreaterThan(0);
    stepper.snapTo({ x: 0.77, y: 0.9, stepDistance: 0 });
    expect(stepper.getAccumulator()).toBe(0);
    expect(stepper.getLatest()).toMatchObject({ x: 0.77, y: 0.9 });
  });
});
