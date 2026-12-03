/**
 * cupScreenDimmer.ts — Bộ điều khiển làm tối dần màn hình Cốc theo `PRESENCE` (D27)
 * =================================================================================
 * Khi người dùng vắng mặt lâu (`presence === 'away'`):
 * - Sau `dimStartDelayMs` (mặc định 30 giây kể từ khi đã xác nhận `away`): giảm độ sáng mức 1 (`dimming`).
 * - Sau `deepDimDelayMs` (mặc định 60 giây kể từ khi đã xác nhận `away`): giảm độ sáng sâu (`dimmed`).
 * Khi phát hiện có người (`presence === 'present'`) hoặc có tương tác chạm/phím:
 * - Huỷ bộ đếm và trả màn hình về độ sáng đầy đủ (`bright`) ngay lập tức.
 */
import type { PresenceState } from './bodyLinkCodec';

export const DEFAULT_AWAY_DIM_START_MS = 30_000;
export const DEFAULT_AWAY_DEEP_DIM_MS = 60_000;

export const DIM_LEVEL_BRIGHTNESS = {
  bright: 1,
  dimming: 0.48,
  dimmed: 0.18,
} as const;

export type CupScreenDimLevel = keyof typeof DIM_LEVEL_BRIGHTNESS;

export interface CupScreenDimSnapshot {
  level: CupScreenDimLevel;
  brightness: number;
  isDimmed: boolean;
  reason: 'active' | 'away_prolonged';
}

export interface CupScreenDimmerOptions {
  /** Độ trễ sau khi `PRESENCE` chuyển sang `away` trước khi màn hình bắt đầu tối nhẹ (ms). */
  dimStartDelayMs?: number;
  /** Độ trễ sau khi `PRESENCE` chuyển sang `away` trước khi màn hình tối sâu (ms). */
  deepDimDelayMs?: number;
  onChange?: (snapshot: CupScreenDimSnapshot) => void;
}

function createSnapshot(level: CupScreenDimLevel): CupScreenDimSnapshot {
  return {
    level,
    brightness: DIM_LEVEL_BRIGHTNESS[level],
    isDimmed: level !== 'bright',
    reason: level === 'bright' ? 'active' : 'away_prolonged',
  };
}

export class CupScreenDimmerController {
  private readonly dimStartDelayMs: number;
  private readonly deepDimDelayMs: number;
  private readonly onChange?: (snapshot: CupScreenDimSnapshot) => void;

  private presence: PresenceState | 'unknown' = 'unknown';
  private level: CupScreenDimLevel = 'bright';
  private dimStartTimer: ReturnType<typeof setTimeout> | null = null;
  private deepDimTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(options: CupScreenDimmerOptions = {}) {
    const startMs = Math.max(0, options.dimStartDelayMs ?? DEFAULT_AWAY_DIM_START_MS);
    const deepMs = Math.max(startMs, options.deepDimDelayMs ?? DEFAULT_AWAY_DEEP_DIM_MS);
    this.dimStartDelayMs = startMs;
    this.deepDimDelayMs = deepMs;
    this.onChange = options.onChange;
  }

  getSnapshot(): CupScreenDimSnapshot {
    return createSnapshot(this.level);
  }

  getPresence(): PresenceState | 'unknown' {
    return this.presence;
  }

  private clearTimers(): void {
    if (this.dimStartTimer !== null) {
      clearTimeout(this.dimStartTimer);
      this.dimStartTimer = null;
    }
    if (this.deepDimTimer !== null) {
      clearTimeout(this.deepDimTimer);
      this.deepDimTimer = null;
    }
  }

  private setLevel(next: CupScreenDimLevel): void {
    if (this.level === next) return;
    this.level = next;
    this.onChange?.(createSnapshot(next));
  }

  private scheduleAwayDimming(): void {
    this.clearTimers();

    if (this.dimStartDelayMs <= 0) {
      this.setLevel(this.deepDimDelayMs <= 0 ? 'dimmed' : 'dimming');
    } else {
      this.dimStartTimer = setTimeout(() => {
        this.dimStartTimer = null;
        if (this.presence !== 'away') return;
        this.setLevel('dimming');
      }, this.dimStartDelayMs);
    }

    if (this.deepDimDelayMs > 0) {
      this.deepDimTimer = setTimeout(() => {
        this.deepDimTimer = null;
        if (this.presence !== 'away') return;
        this.setLevel('dimmed');
      }, this.deepDimDelayMs);
    }
  }

  /** Cập nhật trạng thái hiện diện mới nhất từ `PRESENCE`. */
  updatePresence(state: PresenceState | 'unknown'): void {
    const prev = this.presence;
    this.presence = state;

    if (state === 'away') {
      // Đã đang đếm hoặc đã tối từ lần `away` trước: giữ nguyên lịch trình hiện tại.
      if (prev === 'away' && (this.dimStartTimer !== null || this.deepDimTimer !== null || this.level !== 'bright')) {
        return;
      }
      this.scheduleAwayDimming();
      return;
    }

    // Có người (`present`) hoặc tắt theo dõi hiện diện (`unknown`): sáng lại ngay.
    this.clearTimers();
    this.setLevel('bright');
  }

  /** Đánh thức màn hình khi có chạm/phím/mở mic; nếu vẫn đang `away` thì đặt lại bộ đếm tối dần. */
  wakeByInteraction(): void {
    this.clearTimers();
    this.setLevel('bright');
    if (this.presence === 'away') {
      this.scheduleAwayDimming();
    }
  }

  dispose(): void {
    this.clearTimers();
  }
}
