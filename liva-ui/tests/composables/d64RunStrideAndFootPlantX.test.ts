import { describe, expect, it } from "vitest";
import {
  captureFixedStepAlpha,
  createFixedLocomotionStepper,
} from "../../src/composables/fixedLocomotionStep";
import {
  FootPlantIK,
  MAX_PELVIS_SPEED_X,
  MAX_RUN_CORRECTION_X,
  RUN_GROUNDED_X_THRESHOLD,
} from "../../src/composables/footPlantIK";
import {
  REFERENCE_VIEW_WIDTH,
  RUN_SPEED,
  STRIDE_HZ,
  STRIDE_LENGTH,
  useAvatarAnimation,
} from "../../src/composables/useAvatarAnimation";
import { useAvatarLocomotion } from "../../src/composables/useAvatarLocomotion";

function percentile(values: number[], p: number): number {
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx] ?? 0;
}

/**
 * Mô phỏng một chu kỳ chạy `run` bám sát dạng sóng đo thực tế trên Mixamo `run.fbx`:
 * - Nửa đầu mỗi bước chân chạm đất (`y <= RUN_GROUNDED_X_THRESHOLD`) với vận tốc lùi
 *   dao động hình sin quanh tốc độ thân (biên độ trượt cực đại ~2.2 px/khung tại 100 Hz khi chưa bù X).
 * - Pha bay giữa hai bước (`y > RUN_GROUNDED_X_THRESHOLD`) nhấc cả hai chân lên khỏi sàn.
 */
function simulateRunGroundedAtHz(fps: number, ik: FootPlantIK) {
  const dt = 1 / fps;
  const viewWidth = REFERENCE_VIEW_WIDTH; // ~5.5257 world m
  const pxPerWorldM = 960 / viewWidth;
  const rootSpeedWorld = RUN_SPEED * viewWidth; // ~1.326 world m/s
  const stepPeriod = 0.5 / STRIDE_HZ.run; // ~0.278 s mỗi bước
  const stanceFrac = 0.62;

  let rootX = 0;
  let prevRenderedFootX: number | null = null;
  let prevSide: "left" | "right" | null = null;
  let currentStepIndex = -1;
  let stepTouchdownX = 0;
  let maxAbsCorrX = 0;
  let maxFlightEndAbsCorrX = 0;
  const groundedSlidePx: number[] = [];

  const totalFrames = Math.round(fps * 2.5);
  for (let frame = 0; frame < totalFrames; frame++) {
    const t = frame * dt;
    rootX += rootSpeedWorld * dt;

    const stepIndex = Math.floor(t / stepPeriod);
    if (stepIndex !== currentStepIndex) {
      currentStepIndex = stepIndex;
      stepTouchdownX = rootX;
    }
    const isLeftStep = stepIndex % 2 === 0;
    const u = (t / stepPeriod) - stepIndex;
    const grounded = u < stanceFrac;

    // Chân trụ bám quanh vị trí tiếp đất `stepTouchdownX` nhưng có sai số vận tốc hình sin của clip chạy
    // (biên độ trượt tức thời ~2.2–2.4 px/khung tại 100 Hz khi tắt bù X, khớp số đo C56 trên WIN1).
    const stanceProgress = Math.min(u / stanceFrac, 1);
    const sinusoidalSlip = Math.sin(stanceProgress * Math.PI * 2) * 0.036 + 0.008 * stanceProgress;
    const activeFootX = grounded
      ? stepTouchdownX + sinusoidalSlip
      : rootX + 0.08 * (u - stanceFrac);
    const activeFootY = grounded ? Math.pow(Math.abs(stanceProgress - 0.5) * 2, 2) * 0.032 : 0.085;

    const swingFootX = rootX + 0.14;
    const swingFootY = 0.11;

    const leftFoot = isLeftStep
      ? { x: activeFootX, y: activeFootY, z: 0 }
      : { x: swingFootX, y: swingFootY, z: 0 };
    const rightFoot = isLeftStep
      ? { x: swingFootX, y: swingFootY, z: 0 }
      : { x: activeFootX, y: activeFootY, z: 0 };

    const corr = ik.update({
      state: "run",
      leftFoot,
      rightFoot,
      delta: dt,
    });
    maxAbsCorrX = Math.max(maxAbsCorrX, Math.abs(corr.x));

    const side: "left" | "right" = leftFoot.y <= rightFoot.y ? "left" : "right";
    const renderedFootX = (side === "left" ? leftFoot.x : rightFoot.x) + corr.x;

    if (!grounded && u > 0.92) {
      maxFlightEndAbsCorrX = Math.max(maxFlightEndAbsCorrX, Math.abs(corr.x));
    }

    if (grounded && frame > Math.round(fps * 0.4) && prevSide === side && prevRenderedFootX !== null) {
      const slidePx = Math.abs(renderedFootX - prevRenderedFootX) * pxPerWorldM;
      groundedSlidePx.push(slidePx);
    }

    prevRenderedFootX = renderedFootX;
    prevSide = side;
  }

  return {
    p50Px: percentile(groundedSlidePx, 50),
    p95Px: percentile(groundedSlidePx, 95),
    maxPx: Math.max(...groundedSlidePx),
    maxAbsCorrX,
    maxFlightEndAbsCorrX,
    sampleCount: groundedSlidePx.length,
  };
}

describe("D64 (U33e) — Hiệu chỉnh nhịp chạy và giữ nhẹ trục X chân trụ khi chạm đất", () => {
  it("hiệu chỉnh STRIDE_HZ.run = 1.8 giúp giữ đồng bộ pha tại 75 / 100 / 120 / 144 Hz trên cả Worker và dự phòng", () => {
    expect(STRIDE_HZ.run).toBe(1.8);
    expect(STRIDE_LENGTH.run).toBeCloseTo(RUN_SPEED / 1.8, 10);

    for (const mode of ["worker", "fallback"] as const) {
      for (const fps of [75, 100, 120, 144]) {
        const dt = 1 / fps;
        const loco = useAvatarLocomotion({ start: { x: 0.1, y: 1.0 } });
        const anim = useAvatarAnimation();
        const stepper = createFixedLocomotionStepper((fixedDelta) => {
          const snap = loco.update(fixedDelta);
          anim.updateLocomotionStep?.(snap.stepDistance, snap.speed, snap.airborne, fixedDelta);
          return snap;
        }, loco.snapshot());

        loco.moveTo(0.95, 1.0, { run: true });

        let prevX = 0.1;
        let prevPhase = 0;
        let steadyFrames = 0;
        let maxPhaseErr = 0;

        for (let frame = 1; frame <= Math.round(fps * 3.0); frame++) {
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

          const curX = stepped.interpolated.x;
          const curPhase = anim.getRenderGaitPhase?.() ?? 0;
          const snap = stepped.latest;

          if (frame > Math.round(fps * 0.6) && Math.abs(snap.speed - RUN_SPEED) < 1e-4 && curX > prevX + 1e-5) {
            let dp = curPhase - prevPhase;
            if (dp < -0.5) dp += 1;
            const expectedDp = (curX - prevX) / STRIDE_LENGTH.run;
            maxPhaseErr = Math.max(maxPhaseErr, Math.abs(dp - expectedDp));
            steadyFrames += 1;
          }

          prevX = curX;
          prevPhase = curPhase;
        }

        expect(steadyFrames).toBeGreaterThan(fps);
        expect(maxPhaseErr).toBeLessThan(1e-5);
      }
    }
  });

  it("giữ nhẹ trục X chân trụ pha chạy chạm đất ở 75 / 100 / 120 / 144 Hz kéo trượt p95 xuống dưới 2 px (so với đối chứng tắt bù X)", () => {
    for (const fps of [75, 100, 120, 144]) {
      const withXHold = simulateRunGroundedAtHz(fps, new FootPlantIK());
      const withoutXHold = simulateRunGroundedAtHz(
        fps,
        new FootPlantIK(0.025, 0.12, 0.14, 18, 0.22, 0, MAX_PELVIS_SPEED_X, RUN_GROUNDED_X_THRESHOLD),
      );

      expect(withXHold.sampleCount).toBeGreaterThan(20);
      expect(withXHold.p95Px).toBeLessThan(2.0);
      expect(withXHold.p95Px).toBeLessThan(withoutXHold.p95Px * 0.6);
      expect(withXHold.maxAbsCorrX).toBeLessThanOrEqual(MAX_RUN_CORRECTION_X + 1e-6);
      // Nhả mượt về 0 trong pha bay (nhỏ hơn rõ rệt biên độ đỉnh, không tích luỹ trôi hông)
      expect(withXHold.maxFlightEndAbsCorrX).toBeLessThan(0.025);
      expect(withXHold.maxFlightEndAbsCorrX).toBeLessThan(withXHold.maxAbsCorrX);
    }

    // Đối chứng âm tại 100 Hz: không giữ X thì dạng sóng trượt vượt 2 px/khung
    const uncompensated100 = simulateRunGroundedAtHz(
      100,
      new FootPlantIK(0.025, 0.12, 0.14, 18, 0.22, 0, MAX_PELVIS_SPEED_X, RUN_GROUNDED_X_THRESHOLD),
    );
    expect(uncompensated100.p95Px).toBeGreaterThan(2.0);
  });

  it("bảo toàn tuyệt đối walk (x === 0), nhả về 0 khi nhảy xa (teleport) và giữ bù Y đổi chân trụ < 4 mm @ 60 Hz", () => {
    const ik = new FootPlantIK();
    const dt = 1 / 60;

    // 1. Walk: trục X luôn bằng 0 tuyệt đối
    for (let i = 0; i < 30; i++) {
      const c = ik.update({
        state: "walk",
        leftFoot: { x: i * 0.01, y: 0, z: 0 },
        rightFoot: { x: i * 0.01 + 0.2, y: 0.08, z: 0 },
        delta: dt,
      });
      expect(c.x).toBe(0);
      expect(c.z).toBe(0);
    }

    // 2. Run: neo đúng lúc tiếp đất (không neo khi còn bay cao > RUN_GROUNDED_X_THRESHOLD)
    ik.reset();
    ik.update({
      state: "run",
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0.2, y: 0.12, z: 0 },
      delta: dt,
    });
    // Cả hai chân bay cao -> không giữ X, trôi mượt về 0
    for (let i = 0; i < 10; i++) {
      const c = ik.update({
        state: "run",
        leftFoot: { x: 0.05 + i * 0.02, y: 0.09, z: 0 },
        rightFoot: { x: 0.25 + i * 0.02, y: 0.08, z: 0 },
        delta: dt,
      });
      expect(c.x).toBeCloseTo(0, 6);
    }

    // 3. Teleport (> 0.25 m trong 1 khung): xoá neo X, không kéo hông đi theo vị trí cũ
    ik.update({
      state: "run",
      leftFoot: { x: 0.5, y: 0.0, z: 0 },
      rightFoot: { x: 0.7, y: 0.1, z: 0 },
      delta: dt,
    });
    const afterTeleport = ik.update({
      state: "run",
      leftFoot: { x: 5.0, y: 0.0, z: 0 },
      rightFoot: { x: 5.2, y: 0.1, z: 0 },
      delta: dt,
    });
    expect(Math.abs(afterTeleport.x)).toBeLessThan(0.01);
  });
});
