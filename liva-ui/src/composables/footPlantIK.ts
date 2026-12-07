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

/**
 * D64 (U33e): Giữ nhẹ trục X của bàn chân trụ trong pha chạy chạm đất (`run`).
 * - Chỉ neo `xAnchor` đúng thời điểm bàn chân chạm vùng sát sàn (không neo khi chân còn bay trên không),
 *   và nhả mượt về 0 bằng lò xo giảm chấn khi chân nhấc vào pha bay.
 * - Không đụng trục X của `walk` để bảo toàn tuyệt đối kết quả `pure_walk` (< 1 px).
 */
export const MAX_RUN_CORRECTION_X = 0.05;
export const MAX_PELVIS_SPEED_X = 0.85;
export const RUN_GROUNDED_X_THRESHOLD = 0.042;
const RUN_X_RELEASE_RESPONSE = 18;
const RUN_X_RELEASE_MAX_SPEED = 0.45;
const RUN_X_TELEPORT_RESET_M = 0.25;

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
  private runAnchorX: number | null = null;
  private lockTime = 0;
  private currentCorrection: Point3 = ZERO();
  private correctionVelocityX = 0;
  private correctionVelocityY = 0;
  private readonly liftThreshold: number;
  private readonly minimumLockSeconds: number;
  private readonly maximumCorrection: number;
  private readonly correctionResponse: number;
  private readonly maxPelvisSpeed: number;
  private readonly maxRunCorrectionX: number;
  private readonly maxPelvisSpeedX: number;
  private readonly runGroundedXThreshold: number;

  constructor(
    liftThreshold = 0.025,
    minimumLockSeconds = 0.12,
    maximumCorrection = 0.14,
    correctionResponse = 18,
    maxPelvisSpeed = MAX_PELVIS_SPEED,
    maxRunCorrectionX = MAX_RUN_CORRECTION_X,
    maxPelvisSpeedX = MAX_PELVIS_SPEED_X,
    runGroundedXThreshold = RUN_GROUNDED_X_THRESHOLD,
  ) {
    this.liftThreshold = liftThreshold;
    this.minimumLockSeconds = minimumLockSeconds;
    this.maximumCorrection = maximumCorrection;
    this.correctionResponse = correctionResponse;
    this.maxPelvisSpeed = maxPelvisSpeed;
    this.maxRunCorrectionX = maxRunCorrectionX;
    this.maxPelvisSpeedX = maxPelvisSpeedX;
    this.runGroundedXThreshold = runGroundedXThreshold;
  }

  reset() {
    this.lockedSide = null;
    this.anchor = null;
    this.groundY = null;
    this.runAnchorX = null;
    this.lockTime = 0;
    this.currentCorrection = ZERO();
    this.correctionVelocityX = 0;
    this.correctionVelocityY = 0;
  }

  private dampAxis(
    current: number,
    velocity: number,
    target: number,
    omega: number,
    maxSpeed: number,
    safeDelta: number,
  ): { value: number; velocity: number } {
    const displacement = current - target;
    const temp = (velocity + omega * displacement) * safeDelta;
    const exp = Math.exp(-omega * safeDelta);
    let nextVelocity = (velocity - omega * temp) * exp;
    let nextValue = target + (displacement + temp) * exp;

    const maxStep = maxSpeed * safeDelta;
    const step = nextValue - current;
    if (Math.abs(step) > maxStep) {
      const sign = Math.sign(step);
      nextValue = current + sign * maxStep;
      nextVelocity = sign * maxSpeed;
    }

    if (Math.abs(nextValue - target) < 1e-6 && Math.abs(nextVelocity) < 1e-5) {
      nextValue = target;
      nextVelocity = 0;
    }

    return { value: nextValue, velocity: nextVelocity };
  }

  /**
   * Giảm chấn bậc 2 (critically damped spring) kết hợp giới hạn vận tốc tối đa
   * `maxPelvisSpeed` (trục Y) và `maxPelvisSpeedX` (trục X chỉ cho pha `run` chạm đất)
   * để tránh giật hông (pelvis pop) khi đổi chân trụ.
   */
  private dampCorrection(target: Point3, delta: number, xHolding = false): Point3 {
    const safeDelta = Number.isFinite(delta) && delta > 0 ? delta : 0;
    if (safeDelta <= 0) {
      return { ...this.currentCorrection };
    }

    const nextY = this.dampAxis(
      this.currentCorrection.y,
      this.correctionVelocityY,
      target.y,
      this.correctionResponse,
      this.maxPelvisSpeed,
      safeDelta,
    );
    let nextX: { value: number; velocity: number };
    if (
      this.maxRunCorrectionX > 0 &&
      (target.x !== 0 || this.currentCorrection.x !== 0 || this.correctionVelocityX !== 0)
    ) {
      if (xHolding) {
        // Khi chân trụ đang bám sàn (`runAnchorX` nối liên tục từ `currentCorrection.x` nên không nhảy bậc):
        // bám thẳng `target.x` có giới hạn tốc độ `maxPelvisSpeedX` để triệt độ trễ pha ở cả 60–144 Hz.
        const maxStepX = this.maxPelvisSpeedX * safeDelta;
        const deltaX = target.x - this.currentCorrection.x;
        const clampedStepX = Math.min(Math.max(deltaX, -maxStepX), maxStepX);
        const value = this.currentCorrection.x + clampedStepX;
        const velocity = clampedStepX / safeDelta;
        nextX = { value, velocity };
      } else {
        // Khi chân nhấc vào pha bay hoặc đổi chân trụ: nhả mượt về 0 bằng lò xo giảm chấn.
        nextX = this.dampAxis(
          this.currentCorrection.x,
          this.correctionVelocityX,
          target.x,
          RUN_X_RELEASE_RESPONSE,
          Math.min(this.maxPelvisSpeedX, RUN_X_RELEASE_MAX_SPEED),
          safeDelta,
        );
      }
    } else {
      nextX = { value: 0, velocity: 0 };
    }

    this.correctionVelocityX = nextX.velocity;
    this.correctionVelocityY = nextY.velocity;
    this.currentCorrection = { x: nextX.value, y: nextY.value, z: 0 };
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

    const clampX = (value: number) =>
      Math.min(Math.max(value, -this.maxRunCorrectionX), this.maxRunCorrectionX);
    const computeRunTargetX = (foot: Point3): { targetX: number; holding: boolean } => {
      if (frame.state !== "run" || this.maxRunCorrectionX <= 0) {
        this.runAnchorX = null;
        return { targetX: 0, holding: false };
      }
      // Chỉ giữ X khi chân trụ thực sự nằm trong vùng chạm sàn (`<= runGroundedXThreshold`);
      // khi chân bay trên không thì xoá neo để nhả mượt về 0 và neo mới đúng lúc tiếp đất.
      const isGroundedForX = foot.y <= this.groundY! + this.runGroundedXThreshold;
      if (!isGroundedForX) {
        this.runAnchorX = null;
        return { targetX: 0, holding: false };
      }
      if (this.runAnchorX === null) {
        // Neo liên tục tại vị trí đang hiển thị của chân lúc chạm vùng sát sàn (không giật bậc).
        this.runAnchorX = foot.x + this.currentCorrection.x;
        return { targetX: clampX(this.currentCorrection.x), holding: true };
      }
      const raw = this.runAnchorX - foot.x;
      if (!Number.isFinite(raw) || Math.abs(raw) > RUN_X_TELEPORT_RESET_M) {
        this.runAnchorX = foot.x;
        return { targetX: 0, holding: false };
      }
      return { targetX: clampX(raw), holding: true };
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
      this.runAnchorX = null;
      this.lockTime = 0;
      if (!inRunFlightPhase) {
        const planeBlend = 1 - Math.exp(-3 * safeDelta);
        this.groundY = this.groundY + (candidatePoint.y - this.groundY) * planeBlend;
      }
      const { targetX, holding } = computeRunTargetX(candidatePoint);
      return this.dampCorrection(
        {
          x: targetX,
          y: clamp(runAwareTargetY(candidatePoint.y)),
          z: 0,
        },
        safeDelta,
        holding,
      );
    }

    const { targetX, holding } = computeRunTargetX(lockedPoint);
    return this.dampCorrection(
      {
        x: targetX,
        y: clamp(runAwareTargetY(lockedPoint.y)),
        z: 0,
      },
      safeDelta,
      holding,
    );
  }
}
