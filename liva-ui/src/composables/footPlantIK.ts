export type LocomotionState = "idle" | "walk" | "run" | "jump" | "dangle";

export interface Point3 {
  x: number;
  y: number;
  z: number;
}

export interface FootPlantFrame {
  state: LocomotionState;
  leftFoot: Point3;
  rightFoot: Point3;
  delta: number;
}

type FootSide = "left" | "right";

/** Vận tốc bù dọc cực đại của hông (m/s) — ở 60 Hz tương đương <= 0.00367 m/khung (< 4 mm). */
export const MAX_PELVIS_SPEED = 0.22;

const ZERO = (): Point3 => ({ x: 0, y: 0, z: 0 });

/**
 * Đo độ trượt ngang của bàn chân trụ giữa hai khung hình theo pixel màn hình.
 * Trả về 0 nếu đầu vào không hữu hạn.
 */
export function computeFootSlidePx(
  prevFootScreenX: number,
  currFootScreenX: number,
  viewportWidthPx = 1920,
): number {
  if (
    !Number.isFinite(prevFootScreenX) ||
    !Number.isFinite(currFootScreenX) ||
    !Number.isFinite(viewportWidthPx) ||
    viewportWidthPx <= 0
  ) {
    return 0;
  }
  return Math.abs(currFootScreenX - prevFootScreenX) * viewportWidthPx;
}

/**
 * Đo sai lệch giữa dịch chuyển gốc thực tế (`rootDeltaNorm`) và quãng đường
 * mà chu kỳ bước chân đi được (`phaseDeltaCycles * effectiveStrideNorm`), quy ra pixel.
 */
export function computeStrideMismatchPx(
  rootDeltaNorm: number,
  phaseDeltaCycles: number,
  effectiveStrideNorm: number,
  viewportWidthPx = 1920,
): number {
  if (
    !Number.isFinite(rootDeltaNorm) ||
    !Number.isFinite(phaseDeltaCycles) ||
    !Number.isFinite(effectiveStrideNorm) ||
    !Number.isFinite(viewportWidthPx) ||
    viewportWidthPx <= 0
  ) {
    return 0;
  }
  const footTravelNorm = phaseDeltaCycles * effectiveStrideNorm;
  return Math.abs(Math.abs(rootDeltaNorm) - Math.abs(footTravelNorm)) * viewportWidthPx;
}

export class FootPlantIK {
  private lockedSide: FootSide | null = null;
  private anchor: Point3 | null = null;
  private groundY: number | null = null;
  private lockTime = 0;
  private currentCorrection: Point3 = ZERO();
  private correctionVelocityY = 0;
  private readonly liftThreshold: number;
  private readonly minimumLockSeconds: number;
  private readonly maximumCorrection: number;
  private readonly correctionResponse: number;
  private readonly maxPelvisSpeed: number;

  constructor(
    liftThreshold = 0.025,
    minimumLockSeconds = 0.12,
    maximumCorrection = 0.14,
    correctionResponse = 18,
    maxPelvisSpeed = MAX_PELVIS_SPEED,
  ) {
    this.liftThreshold = liftThreshold;
    this.minimumLockSeconds = minimumLockSeconds;
    this.maximumCorrection = maximumCorrection;
    this.correctionResponse = correctionResponse;
    this.maxPelvisSpeed = maxPelvisSpeed;
  }

  reset() {
    this.lockedSide = null;
    this.anchor = null;
    this.groundY = null;
    this.lockTime = 0;
    this.currentCorrection = ZERO();
    this.correctionVelocityY = 0;
  }

  /**
   * Giảm chấn bậc 2 (critically damped spring) kết hợp giới hạn vận tốc tối đa
   * `maxPelvisSpeed` để tránh giật hông (pelvis pop) khi đổi chân trụ.
   */
  private dampCorrection(target: Point3, delta: number): Point3 {
    const safeDelta = Number.isFinite(delta) && delta > 0 ? delta : 0;
    if (safeDelta <= 0) {
      return { ...this.currentCorrection };
    }

    const omega = this.correctionResponse;
    const displacement = this.currentCorrection.y - target.y;
    const temp = (this.correctionVelocityY + omega * displacement) * safeDelta;
    const exp = Math.exp(-omega * safeDelta);
    let nextVelocity = (this.correctionVelocityY - omega * temp) * exp;
    let nextY = target.y + (displacement + temp) * exp;

    const maxStep = this.maxPelvisSpeed * safeDelta;
    const dy = nextY - this.currentCorrection.y;
    if (Math.abs(dy) > maxStep) {
      const sign = Math.sign(dy);
      nextY = this.currentCorrection.y + sign * maxStep;
      nextVelocity = sign * this.maxPelvisSpeed;
    }

    if (Math.abs(nextY - target.y) < 1e-6 && Math.abs(nextVelocity) < 1e-5) {
      nextY = target.y;
      nextVelocity = 0;
    }

    this.correctionVelocityY = nextVelocity;
    this.currentCorrection = { x: 0, y: nextY, z: 0 };
    return { ...this.currentCorrection };
  }

  update(frame: FootPlantFrame): Point3 {
    if (frame.state !== "walk" && frame.state !== "run") {
      this.reset();
      return ZERO();
    }

    const safeDelta = Number.isFinite(frame.delta) && frame.delta > 0 ? frame.delta : 0;
    const candidate: FootSide = frame.leftFoot.y <= frame.rightFoot.y ? "left" : "right";
    const point = (side: FootSide) => (side === "left" ? frame.leftFoot : frame.rightFoot);
    const clamp = (value: number) =>
      Math.min(Math.max(value, -this.maximumCorrection), this.maximumCorrection);

    if (!this.lockedSide || !this.anchor || this.groundY === null) {
      const firstPoint = point(candidate);
      this.lockedSide = candidate;
      this.anchor = { ...firstPoint };
      this.groundY = firstPoint.y;
      this.lockTime = safeDelta;
      return this.dampCorrection(ZERO(), safeDelta);
    }

    this.lockTime += safeDelta;
    const lockedPoint = point(this.lockedSide);
    const candidatePoint = point(candidate);
    const minFootY = Math.min(frame.leftFoot.y, frame.rightFoot.y);
    // D56 (H4): Trong trạng thái `run`, cả hai bàn chân cùng rời sàn ở pha bay (flight phase).
    // Không kéo tụt `hips.y` xuống sàn để ép chân đang vung trên không cọ lê trên mặt sàn,
    // và không nâng `groundY` theo chân đang bay.
    const inRunFlightPhase =
      frame.state === "run" && minFootY > this.groundY + this.liftThreshold;
    const runAwareTargetY = (footY: number): number => {
      if (inRunFlightPhase) return 0;
      const raw = this.groundY! - footY;
      // Ở `run`, chỉ đẩy lên khi chân lún dưới sàn; không kéo tụt xuống khi chân đang nhấc khỏi sàn.
      return frame.state === "run" ? Math.max(0, raw) : raw;
    };

    if (
      candidate !== this.lockedSide &&
      this.lockTime >= this.minimumLockSeconds &&
      lockedPoint.y - candidatePoint.y > this.liftThreshold
    ) {
      // U33: giữ mặt phẳng tham chiếu `groundY` liên tục thay vì kéo đích đột ngột về ZERO(),
      // chỉ trượt nhẹ mặt phẳng sàn về chân mới khi chân mới thực sự gần sàn (không đang bay).
      this.lockedSide = candidate;
      this.anchor = { ...candidatePoint };
      this.lockTime = 0;
      if (!inRunFlightPhase) {
        const planeBlend = 1 - Math.exp(-3 * safeDelta);
        this.groundY = this.groundY + (candidatePoint.y - this.groundY) * planeBlend;
      }
      return this.dampCorrection(
        {
          x: 0,
          y: clamp(runAwareTargetY(candidatePoint.y)),
          z: 0,
        },
        safeDelta,
      );
    }

    return this.dampCorrection(
      {
        x: 0,
        y: clamp(runAwareTargetY(lockedPoint.y)),
        z: 0,
      },
      safeDelta,
    );
  }
}
