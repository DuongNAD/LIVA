/**
 * cupPresence.ts — Bộ khử rung (debounce) sự kiện `PRESENCE` từ nhận diện mặt trên trang Cốc
 * ===========================================================================================
 * Theo đặc tả `docs/04-ke-hoach/10-body-link-spec.md` §4.10 & `QD-BODYLINK` Q3:
 * - Chuyển sang `present` sau 500 ms nhận diện mặt liên tục.
 * - Chuyển sang `away` sau 15 000 ms liên tục không thấy mặt.
 * - Chỉ phát sự kiện `PresenceData` (`source: 'vision'`); tuyệt đối không chụp hay gửi ảnh.
 */
import type { PresenceData, PresenceState } from './bodyLinkCodec';

export const PRESENCE_ENTER_DEBOUNCE_MS = 500;
export const PRESENCE_AWAY_DEBOUNCE_MS = 15_000;

export interface CupPresenceSample {
  isDetected: boolean;
  confidence?: number;
}

export interface CupPresenceTrackerOptions {
  enterDebounceMs?: number;
  awayDebounceMs?: number;
  now?: () => number;
  onEmit: (payload: PresenceData) => void;
}

export class CupPresenceTracker {
  private readonly enterDebounceMs: number;
  private readonly awayDebounceMs: number;
  private readonly now: () => number;
  private readonly onEmit: (payload: PresenceData) => void;

  private emittedState: PresenceState | null = null;
  private pendingState: PresenceState | null = null;
  private pendingTimer: ReturnType<typeof setTimeout> | null = null;
  private lastConfidence: number | undefined = undefined;

  constructor(options: CupPresenceTrackerOptions) {
    this.enterDebounceMs = options.enterDebounceMs ?? PRESENCE_ENTER_DEBOUNCE_MS;
    this.awayDebounceMs = options.awayDebounceMs ?? PRESENCE_AWAY_DEBOUNCE_MS;
    this.now = options.now ?? (() => Date.now());
    this.onEmit = options.onEmit;
  }

  getEmittedState(): PresenceState | null {
    return this.emittedState;
  }

  getPendingState(): PresenceState | null {
    return this.pendingState;
  }

  private clearPending(): void {
    if (this.pendingTimer !== null) {
      clearTimeout(this.pendingTimer);
      this.pendingTimer = null;
    }
    this.pendingState = null;
  }

  private emit(state: PresenceState): void {
    this.clearPending();
    if (this.emittedState === state) return;
    this.emittedState = state;
    const payload: PresenceData = {
      state,
      source: 'vision',
      timestamp_ms: this.now(),
    };
    if (state === 'present' && typeof this.lastConfidence === 'number' && Number.isFinite(this.lastConfidence)) {
      payload.confidence = Math.max(0, Math.min(1, this.lastConfidence));
    }
    this.onEmit(payload);
  }

  /** Cập nhật mẫu nhận diện mặt mới nhất từ `useFaceTracking` (chỉ cờ boolean + confidence). */
  feed(sample: CupPresenceSample): void {
    const desired: PresenceState = sample.isDetected ? 'present' : 'away';
    if (sample.isDetected && typeof sample.confidence === 'number') {
      this.lastConfidence = sample.confidence;
    }

    // Chưa từng phát trạng thái nào mà không thấy mặt: giữ im (không bắn `away` ngay lúc mới mở).
    if (this.emittedState === null && desired === 'away') {
      this.clearPending();
      return;
    }

    // Trạng thái khớp với trạng thái đã phát: huỷ mọi bộ đếm chuyển ngược đang chờ.
    if (this.emittedState === desired) {
      this.clearPending();
      return;
    }

    // Đang đếm sẵn cho đúng trạng thái đích: giữ nguyên bộ đếm hiện tại.
    if (this.pendingState === desired) {
      return;
    }

    // Bắt đầu đếm mới theo đúng ngưỡng Q3 (500 ms cho có mặt, 15 000 ms cho vắng mặt).
    this.clearPending();
    this.pendingState = desired;
    const delayMs = desired === 'present' ? this.enterDebounceMs : this.awayDebounceMs;
    if (delayMs <= 0) {
      this.emit(desired);
      return;
    }
    this.pendingTimer = setTimeout(() => {
      this.emit(desired);
    }, delayMs);
  }

  reset(): void {
    this.clearPending();
    this.emittedState = null;
    this.lastConfidence = undefined;
  }

  dispose(): void {
    this.clearPending();
  }
}
