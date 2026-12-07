import { describe, expect, it } from "vitest";
import {
  FootPlantIK,
  computeFootSlidePx,
  computeStrideMismatchPx,
} from "../../src/composables/footPlantIK";

describe("FootPlantIK", () => {
  it("eliminates horizontal (x, z) translation to prevent sawtooth wave pelvis stutter while avatar advances", () => {
    const ik = new FootPlantIK();
    const first = ik.update({
      state: "walk",
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0.2, y: 0.08, z: 0 },
      delta: 1 / 60,
    });
    let moved = first;
    for (let frame = 0; frame < 20; frame++) {
      moved = ik.update({
        state: "walk",
        leftFoot: { x: 0.06, y: 0, z: 0 },
        rightFoot: { x: 0.25, y: 0.07, z: 0 },
        delta: 1 / 60,
      });
    }

    expect(first).toEqual({ x: 0, y: 0, z: 0 });
    // Horizontal translation is zeroed out to eliminate cyclic snapback
    expect(moved.x).toBeCloseTo(0, 5);
    expect(moved.y).toBeCloseTo(0, 5);
    expect(moved.z).toBeCloseTo(0, 5);
  });

  it("applies smooth vertical damping when foot height changes", () => {
    const ik = new FootPlantIK();
    // Anchor left foot at y = 0
    ik.update({
      state: "walk",
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0.2, y: 0.08, z: 0 },
      delta: 1 / 60,
    });

    // Foot height changes vertically to y = 0.04 (stepping down relative to anchor)
    let moved = { x: 0, y: 0, z: 0 };
    for (let frame = 0; frame < 20; frame++) {
      moved = ik.update({
        state: "walk",
        leftFoot: { x: 0.05, y: 0.04, z: 0 },
        rightFoot: { x: 0.25, y: 0.08, z: 0 },
        delta: 1 / 60,
      });
    }

    expect(moved.x).toBe(0);
    expect(moved.z).toBe(0);
    // Vertical correction damps toward anchor.y - lockedPoint.y = -0.04
    expect(moved.y).toBeCloseTo(-0.04, 2);
  });

  it("switches the anchor to the other foot once the planted foot lifts", () => {
    const ik = new FootPlantIK();
    ik.update({
      state: "run",
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0.2, y: 0.1, z: 0 },
      delta: 0.2,
    });
    const switched = ik.update({
      state: "run",
      leftFoot: { x: 0.08, y: 0.12, z: 0 },
      rightFoot: { x: 0.25, y: 0, z: 0 },
      delta: 1 / 60,
    });
    let after = switched;
    for (let frame = 0; frame < 20; frame++) {
      after = ik.update({
        state: "run",
        leftFoot: { x: 0.1, y: 0.14, z: 0 },
        rightFoot: { x: 0.29, y: 0, z: 0 },
        delta: 1 / 60,
      });
    }

    expect(switched).toEqual({ x: 0, y: 0, z: 0 });
    // D64 (U33e): khi chân trụ phải chạm đất ở `run` và trượt từ 0.25 -> 0.29 (+0.04 m),
    // trục X giữ nhẹ ngược chiều (-0.04 m, nằm trong giới hạn MAX_RUN_CORRECTION_X) để triệt trượt ngang.
    expect(after.x).toBeCloseTo(-0.04, 4);
    expect(after.z).toBe(0);
  });

  it("hands off foot support smoothly without vertical snapping", () => {
    const ik = new FootPlantIK();
    ik.update({
      state: "run",
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0.2, y: 0.1, z: 0 },
      delta: 0.1,
    });
    const beforeSwitch = ik.update({
      state: "run",
      leftFoot: { x: 0.1, y: 0.02, z: 0 },
      rightFoot: { x: 0.2, y: 0.1, z: 0 },
      delta: 0.1,
    });
    const switched = ik.update({
      state: "run",
      leftFoot: { x: 0.1, y: 0.12, z: 0 },
      rightFoot: { x: 0.2, y: 0, z: 0 },
      delta: 1 / 60,
    });

    expect(Math.abs(switched.y - beforeSwitch.y)).toBeLessThan(0.05);
    expect(switched.x).toBe(0);
    expect(switched.z).toBe(0);
  });

  it("releases the foot lock outside walk and run", () => {
    const ik = new FootPlantIK();
    ik.update({
      state: "walk",
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0.2, y: 0.1, z: 0 },
      delta: 1 / 60,
    });

    expect(ik.update({
      state: "idle",
      leftFoot: { x: 0.1, y: 0, z: 0 },
      rightFoot: { x: 0.3, y: 0, z: 0 },
      delta: 1 / 60,
    })).toEqual({ x: 0, y: 0, z: 0 });
  });

  it("chống giật hông (pelvis pop): đổi chân trụ khi bù sâu vẫn giữ |Δhips.y| < 0.004 m/khung ở 60 Hz (U33)", () => {
    const ik = new FootPlantIK();
    const dt = 1 / 60;

    // Chân trái chạm đất ở y = 0 rồi chìm xuống -0.10 m để tích luỹ bù dọc lớn
    let prev = ik.update({
      state: "run",
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0.2, y: 0.12, z: 0 },
      delta: dt,
    });

    for (let i = 0; i < 40; i++) {
      prev = ik.update({
        state: "run",
        leftFoot: { x: 0.02 * i, y: -0.1, z: 0 },
        rightFoot: { x: 0.2 + 0.02 * i, y: 0.05, z: 0 },
        delta: dt,
      });
    }
    // Bù dọc đã dâng rõ rệt (> 0.08 m) trước khoảnh khắc đổi chân trụ
    expect(prev.y).toBeGreaterThan(0.08);

    // Đổi chân trụ đột ngột: chân trái nhấc lên +0.08 m, chân phải chạm đất ở y = 0
    let maxStepY = 0;
    for (let i = 0; i < 60; i++) {
      const next = ik.update({
        state: "run",
        leftFoot: { x: 0.9, y: 0.08, z: 0 },
        rightFoot: { x: 1.0, y: 0.0, z: 0 },
        delta: dt,
      });
      maxStepY = Math.max(maxStepY, Math.abs(next.y - prev.y));
      prev = next;
    }

    // Tiêu chí U33: không bao giờ bật quá 4 mm / khung ở 60 Hz
    expect(maxStepY).toBeLessThan(0.004);
    expect(Math.abs(prev.y)).toBeLessThan(0.01);
  });

  it("computeFootSlidePx và computeStrideMismatchPx quy đổi độ trượt chân chính xác ra pixel (U33)", () => {
    expect(computeFootSlidePx(0.5, 0.501, 1920)).toBeCloseTo(1.92, 4);
    expect(computeFootSlidePx(Number.NaN, 0.5, 1920)).toBe(0);
    expect(computeFootSlidePx(0.1, 0.2, 0)).toBe(0);

    // Pha khớp quãng đường 1:1 -> sai lệch 0 px
    expect(computeStrideMismatchPx(0.01, 0.01 / 0.08, 0.08, 1920)).toBeCloseTo(0, 6);
    // Lệch 1 khung chạy 0.24 / 60 = 0.004 màn hình -> 7.68 px tại 1920 px
    expect(computeStrideMismatchPx(0.004, 0, 0.126, 1920)).toBeCloseTo(7.68, 4);
    expect(computeStrideMismatchPx(Number.NaN, 0, 0.1, 1920)).toBe(0);
  });

  it("không kéo tụt hông xuống sàn trong pha bay của run và không làm trôi groundY (D56 H4)", () => {
    const ik = new FootPlantIK();
    const dt = 1 / 60;

    // Chân trái chạm sàn ban đầu tại y = 0
    ik.update({
      state: "run",
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0.2, y: 0.1, z: 0 },
      delta: dt,
    });

    // Cả hai chân bước vào pha bay (đều > groundY + liftThreshold = 0.025 m)
    let minCorrectionY = Infinity;
    for (let i = 0; i < 15; i++) {
      const c = ik.update({
        state: "run",
        leftFoot: { x: 0.05 + i * 0.02, y: 0.09, z: 0 },
        rightFoot: { x: 0.25 + i * 0.02, y: 0.06, z: 0 },
        delta: dt,
      });
      minCorrectionY = Math.min(minCorrectionY, c.y);
      // Tuyệt đối không kéo tụt hông xuống âm khi đang bay
      expect(c.y).toBeGreaterThanOrEqual(0);
    }
    expect(minCorrectionY).toBeCloseTo(0, 6);

    // Khi đáp xuống chân phải hơi lún (-0.04 m), groundY không bị trôi lên cao và vẫn đẩy lên chống xuyên sàn
    let landed = { x: 0, y: 0, z: 0 };
    for (let i = 0; i < 20; i++) {
      landed = ik.update({
        state: "run",
        leftFoot: { x: 0.4, y: 0.12, z: 0 },
        rightFoot: { x: 0.5, y: -0.04, z: 0 },
        delta: dt,
      });
    }
    expect(landed.y).toBeGreaterThan(0.03);
    expect(landed.y).toBeLessThan(0.05);
  });

  it("vẫn giữ nguyên bù hai chiều cho walk nhưng chặn kéo âm khi chân đang nhấc ở run (D56 H4)", () => {
    const dt = 1 / 60;
    const ikRun = new FootPlantIK();
    ikRun.update({
      state: "run",
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0.2, y: 0.1, z: 0 },
      delta: dt,
    });
    // Chân trụ trái bắt đầu nhấc lên (+0.02 m) trước khi hết minimumLockSeconds
    let runLift = { x: 0, y: 0, z: 0 };
    for (let i = 0; i < 6; i++) {
      runLift = ikRun.update({
        state: "run",
        leftFoot: { x: 0.05, y: 0.02, z: 0 },
        rightFoot: { x: 0.2, y: 0.08, z: 0 },
        delta: dt,
      });
    }
    expect(runLift.y).toBe(0);
  });
});
