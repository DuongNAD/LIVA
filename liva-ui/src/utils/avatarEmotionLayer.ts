/**
 * Lớp cảm xúc của avatar VRM: một cảm xúc tại một thời điểm, lên dần, giữ, rồi tự tắt.
 *
 * Trước đây worker gọi `expressionManager.setValue(expr, w)` một lần rồi bỏ đó, nên
 * mỗi lần `TRIGGER_MOTION` lại cộng thêm một biểu cảm và không cái nào về 0. Lớp này
 * giữ trọng số hiện tại của từng cảm xúc và ghi lại mỗi frame cho tới khi nó về 0,
 * rồi ghi 0 đúng một lần và thôi chạm vào biểu cảm đó — để vi biểu cảm, barge-in và
 * face tracking vẫn dùng chung các tên `happy`/`surprised`… như cũ.
 *
 * Dùng chung cho `workers/avatarWorker.ts` và bản dự phòng `composables/use3DModel.ts`.
 * Không phụ thuộc three.js: chỉ cần một `sink` có `setValue(name, weight)`.
 */

export const EMOTION_EXPRESSIONS = ['happy', 'sad', 'angry', 'surprised', 'relaxed'] as const;
export type EmotionExpression = (typeof EMOTION_EXPRESSIONS)[number];

/** Cường độ mặc định khi LLM chèn thẻ cảm xúc. */
export const DEFAULT_EMOTION_INTENSITY = 0.7;
/** Thời gian giữ mặc định (giây), tính từ lúc đặt, gồm cả đoạn lên dần. */
export const DEFAULT_EMOTION_HOLD_S = 4;
/**
 * Trần cường độ khi avatar đang nói. Preset cảm xúc VRM thường đặt
 * `overrideMouth: "blend"`, tức khẩu hình bị nhân với (1 − trọng số cảm xúc):
 * happy 0,7 thì miệng chỉ còn mở 30 %. Giữ ≤ 0,45 để khẩu hình còn ≥ 55 %.
 */
export const SPEAKING_EMOTION_CAP = 0.45;

const RISE_TAU_S = 0.1;
const FALL_TAU_S = 0.3;
const SNAP_EPSILON = 0.002;

const emotionNames = new Set<string>(EMOTION_EXPRESSIONS);

export function isEmotionExpression(name: string): name is EmotionExpression {
  return emotionNames.has(name);
}

export interface ExpressionSink {
  setValue(name: string, weight: number): void;
}

export interface EmotionUpdateOptions {
  /** Không ghi gì (face tracking đang điều khiển mặt). Đồng hồ giữ vẫn chạy. */
  paused?: boolean;
  /** Avatar đang nói: hạ trần cường độ để khẩu hình còn đọc được. */
  speaking?: boolean;
}

function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

export class EmotionLayer {
  private readonly weights = new Map<EmotionExpression, number>();
  /** Biểu cảm đã ghi khác 0 ở frame trước — cần một lần ghi 0 khi tắt. */
  private readonly written = new Set<EmotionExpression>();
  private target: EmotionExpression | null = null;
  private targetWeight = 0;
  private holdRemaining = 0;
  private sustained = false;

  /**
   * Hiện `emotion` (lên dần, giữ `holdSeconds`, rồi tắt dần). `neutral` tắt dần
   * cảm xúc đang hiện. Đổi sang cảm xúc khác thì hai cái chuyển chéo nhau.
   * Trả `false` nếu tên không phải cảm xúc đã biết.
   */
  set(
    emotion: string,
    intensity: number = DEFAULT_EMOTION_INTENSITY,
    holdSeconds: number = DEFAULT_EMOTION_HOLD_S
  ): boolean {
    if (emotion === 'neutral') {
      this.release();
      return true;
    }
    if (!isEmotionExpression(emotion)) return false;
    this.target = emotion;
    this.targetWeight = clamp01(intensity);
    this.holdRemaining = Math.max(0, Number.isFinite(holdSeconds) ? holdSeconds : 0);
    this.sustained = true;
    return true;
  }

  /**
   * Phản ứng ngắn (bấm vào avatar, bắt đầu nghĩ). Bị bỏ qua khi một cảm xúc do
   * `set()` đặt vẫn còn trong thời gian giữ, để không đè lên cảm xúc LLM chọn.
   */
  pulse(emotion: string, intensity: number, holdSeconds: number): boolean {
    if (this.sustained && this.holdRemaining > 0) return false;
    if (!isEmotionExpression(emotion)) return false;
    this.target = emotion;
    this.targetWeight = clamp01(intensity);
    this.holdRemaining = Math.max(0, Number.isFinite(holdSeconds) ? holdSeconds : 0);
    this.sustained = false;
    return true;
  }

  /** Tắt dần cảm xúc đang hiện. */
  release(): void {
    this.holdRemaining = 0;
    this.targetWeight = 0;
    this.sustained = false;
  }

  /** Bỏ hết trạng thái ngay, không ghi gì (đổi mô hình, dispose). */
  reset(): void {
    this.weights.clear();
    this.written.clear();
    this.target = null;
    this.targetWeight = 0;
    this.holdRemaining = 0;
    this.sustained = false;
  }

  /** Còn cảm xúc đang lên, đang giữ hoặc đang tắt dần. */
  isActive(): boolean {
    return (this.target !== null && this.targetWeight > 0) || this.weights.size > 0;
  }

  getWeight(name: string): number {
    return isEmotionExpression(name) ? (this.weights.get(name) ?? 0) : 0;
  }

  /** Đưa trọng số `name` tiến về `goal` một bước, trả trọng số mới. */
  private step(name: EmotionExpression, goal: number, dt: number): number {
    const current = this.weights.get(name) ?? 0;
    if (current === 0 && goal === 0) return 0;
    const tau = goal > current ? RISE_TAU_S : FALL_TAU_S;
    let next = current + (goal - current) * (1 - Math.exp(-dt / tau));
    if (Math.abs(next - goal) < SNAP_EPSILON) next = goal;
    if (next <= 0) {
      this.weights.delete(name);
      return 0;
    }
    this.weights.set(name, next);
    return next;
  }

  update(delta: number, sink: ExpressionSink | null, options: EmotionUpdateOptions = {}): void {
    const dt = Number.isFinite(delta) && delta > 0 ? delta : 0;

    if (this.holdRemaining > 0) {
      this.holdRemaining -= dt;
      if (this.holdRemaining <= 0) this.release();
    }

    const cap = options.speaking ? SPEAKING_EMOTION_CAP : 1;
    // Cảm xúc cũ tắt trước, cảm xúc đích lên sau và không vượt phần còn lại tới 1:
    // khi chuyển chéo, tổng trọng số không quá 1 (preset cảm xúc thường dùng chung
    // các shape key miệng/mí, cộng quá 1 thì méo mặt).
    let othersTotal = 0;
    for (const name of EMOTION_EXPRESSIONS) {
      if (name === this.target) continue;
      othersTotal += this.step(name, 0, dt);
    }
    if (this.target !== null) {
      const goal = Math.min(this.targetWeight, cap, Math.max(0, 1 - othersTotal));
      this.step(this.target, goal, dt);
    }
    if (this.target !== null && this.targetWeight === 0 && !this.weights.has(this.target)) {
      this.target = null;
    }

    if (!sink) return;
    if (options.paused) {
      // Trả mặt cho face tracking: xoá một lần những gì lớp này đã ghi.
      for (const name of this.written) sink.setValue(name, 0);
      this.written.clear();
      return;
    }
    for (const [name, weight] of this.weights) {
      sink.setValue(name, weight);
      this.written.add(name);
    }
    for (const name of this.written) {
      if (!this.weights.has(name)) {
        sink.setValue(name, 0);
        this.written.delete(name);
      }
    }
  }
}
