/**
 * cupTalkButton.ts — Máy trạng thái nút nói / giữ để tắt mic trên trang Cốc (D20)
 * ================================================================================
 * - Bấm nhanh (< HOLD_TO_MUTE_MS): bật/tắt nói (nếu đang tắt mic thì mở mic và vào chế độ nói).
 * - Giữ (>= HOLD_TO_MUTE_MS): bật/tắt trạng thái tắt mic (`muted`), phản hồi ngay khi đủ ngưỡng.
 * - Dùng chung cho cả nút cảm ứng trên màn hình lẫn phím Space (cho tới khi có nút vật lý).
 */

export const HOLD_TO_MUTE_MS = 650;

export type CupMicMode = 'idle' | 'talking' | 'muted';

export interface CupTalkButtonControllerOptions {
  holdToMuteMs?: number;
  onModeChange: (mode: CupMicMode) => void;
}

export class CupTalkButtonController {
  private readonly holdToMuteMs: number;
  private readonly onModeChange: (mode: CupMicMode) => void;

  private mode: CupMicMode = 'idle';
  private pressing = false;
  private holdTriggered = false;
  private holdTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(options: CupTalkButtonControllerOptions) {
    this.holdToMuteMs = options.holdToMuteMs ?? HOLD_TO_MUTE_MS;
    this.onModeChange = options.onModeChange;
  }

  getMode(): CupMicMode {
    return this.mode;
  }

  isPressing(): boolean {
    return this.pressing;
  }

  private setMode(next: CupMicMode): void {
    if (this.mode === next) return;
    this.mode = next;
    this.onModeChange(next);
  }

  private clearHoldTimer(): void {
    if (this.holdTimer !== null) {
      clearTimeout(this.holdTimer);
      this.holdTimer = null;
    }
  }

  pressStart(): void {
    if (this.pressing) return;
    this.pressing = true;
    this.holdTriggered = false;
    this.clearHoldTimer();
    this.holdTimer = setTimeout(() => {
      this.holdTimer = null;
      if (!this.pressing) return;
      this.holdTriggered = true;
      this.setMode(this.mode === 'muted' ? 'idle' : 'muted');
    }, this.holdToMuteMs);
  }

  pressEnd(): void {
    if (!this.pressing) return;
    this.pressing = false;
    this.clearHoldTimer();
    if (this.holdTriggered) {
      this.holdTriggered = false;
      return;
    }
    // Bấm nhanh: chuyển giữa nghỉ/tắt mic -> nói, hoặc đang nói -> nghỉ.
    this.setMode(this.mode === 'talking' ? 'idle' : 'talking');
  }

  pressCancel(): void {
    this.pressing = false;
    this.holdTriggered = false;
    this.clearHoldTimer();
  }

  /** Khi mất kết nối / vào chế độ ngủ: dừng lượt nói đang mở nhưng giữ nguyên trạng thái tắt mic chủ động. */
  forceIdleIfTalking(): void {
    this.pressCancel();
    if (this.mode === 'talking') {
      this.setMode('idle');
    }
  }

  dispose(): void {
    this.pressCancel();
  }
}
