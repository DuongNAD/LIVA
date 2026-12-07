import { ref } from 'vue';

export type TimerKind = 'timer' | 'alarm';

export interface TimerFiredEventPayload {
  id: string;
  kind: TimerKind;
  label: string;
  fireAtMs: number;
  firedAtMs: number;
  cupConnected: boolean;
  cupDeviceId: string | null;
}

export type CupTimerBannerState =
  | {
      mode: 'countdown';
      id: string;
      kind: 'timer';
      label: string;
      remainingMs: number;
    }
  | {
      mode: 'fired';
      id: string;
      kind: TimerKind;
      label: string;
      remainingMs: 0;
    }
  | {
      mode: 'clear';
    };

export const MAX_VISIBLE_TIMER_ALERTS = 5;

const MAX_LABEL_LEN = 200;

function sanitizeText(raw: unknown): string {
  if (typeof raw !== 'string') return '';
  let out = '';
  for (const ch of raw) {
    const code = ch.charCodeAt(0);
    if (code >= 0x20 && code !== 0x7f) {
      out += ch;
    }
  }
  return out.trim().slice(0, MAX_LABEL_LEN);
}

/**
 * Định dạng thời gian còn lại (ms) thành chuỗi `MM:SS` hoặc `HH:MM:SS` gọn cho widget và màn tròn Cốc.
 */
export function formatRemainingMs(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return '00:00';
  const totalSec = Math.ceil(ms / 1000);
  const hours = Math.floor(totalSec / 3600);
  const mins = Math.floor((totalSec % 3600) / 60);
  const secs = totalSec % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  if (hours > 0) {
    return `${pad(hours)}:${pad(mins)}:${pad(secs)}`;
  }
  return `${pad(mins)}:${pad(secs)}`;
}

/**
 * Chuẩn hoá payload sự kiện `timer:fired` từ lõi Rust / Tauri event.
 * Trả `null` nếu payload không hợp lệ (fail-closed, tránh hiện thẻ rỗng).
 */
export function normalizeTimerFiredPayload(raw: unknown): TimerFiredEventPayload | null {
  if (!raw || typeof raw !== 'object') return null;
  const obj = raw as Record<string, unknown>;
  const id = sanitizeText(obj.id);
  if (!id) return null;

  const kind: TimerKind = obj.kind === 'alarm' ? 'alarm' : 'timer';
  const rawLabel = sanitizeText(obj.label);
  const label = rawLabel || (kind === 'alarm' ? 'Báo thức' : 'Hẹn giờ');

  const fireAtRaw = obj.fire_at_ms ?? obj.fireAtMs;
  const firedAtRaw = obj.fired_at_ms ?? obj.firedAtMs;
  const fireAtMs =
    typeof fireAtRaw === 'number' && Number.isFinite(fireAtRaw) ? fireAtRaw : Date.now();
  const firedAtMs =
    typeof firedAtRaw === 'number' && Number.isFinite(firedAtRaw) ? firedAtRaw : fireAtMs;

  const cupConnected = Boolean(obj.cup_connected ?? obj.cupConnected ?? false);
  const rawDeviceId = obj.cup_device_id ?? obj.cupDeviceId;
  const cupDeviceId =
    cupConnected && typeof rawDeviceId === 'string' && rawDeviceId.trim().length > 0
      ? rawDeviceId.trim()
      : null;

  return {
    id,
    kind,
    label,
    fireAtMs,
    firedAtMs,
    cupConnected,
    cupDeviceId,
  };
}

/**
 * Giải mã trường `detail` của khung `0x20 STATE` (Body Link v1) thành trạng thái đếm ngược/báo thức
 * cho màn hình Cốc mà không cần đổi giao thức dây dẫn `crates/liva-body-link`.
 *
 * Định dạng hỗ trợ (khớp `liva-native-core/src/commands/timer.rs`):
 * - `timer_fired:<id>|<kind>|<label>`
 * - `timer_countdown:<id>|<remaining_ms>|<label>`
 * - `timer_clear`
 */
export function parseCupTimerDetail(detail?: string | null): CupTimerBannerState | null {
  if (typeof detail !== 'string') return null;
  const trimmed = detail.trim();
  if (!trimmed) return null;

  if (trimmed === 'timer_clear') {
    return { mode: 'clear' };
  }

  if (trimmed.startsWith('timer_fired:')) {
    const body = trimmed.slice('timer_fired:'.length);
    const [rawId = '', rawKind = 'timer', ...labelParts] = body.split('|');
    const id = sanitizeText(rawId);
    if (!id) return null;
    const kind: TimerKind = rawKind.trim() === 'alarm' ? 'alarm' : 'timer';
    const label =
      sanitizeText(labelParts.join(' ')) || (kind === 'alarm' ? 'Báo thức' : 'Hẹn giờ');
    return {
      mode: 'fired',
      id,
      kind,
      label,
      remainingMs: 0,
    };
  }

  if (trimmed.startsWith('timer_countdown:')) {
    const body = trimmed.slice('timer_countdown:'.length);
    const [rawId = '', rawRemaining = '', ...labelParts] = body.split('|');
    const id = sanitizeText(rawId);
    const remainingMs = Number(rawRemaining);
    if (!id || !Number.isFinite(remainingMs) || remainingMs < 0) return null;
    const label = sanitizeText(labelParts.join(' ')) || 'Hẹn giờ';
    return {
      mode: 'countdown',
      id,
      kind: 'timer',
      label,
      remainingMs,
    };
  }

  return null;
}

/**
 * Quản lý hàng đợi thông báo hẹn giờ/báo thức trên giao diện (chống trùng `id`, giới hạn số thẻ).
 */
export function useTimerNotifications() {
  const activeAlerts = ref<TimerFiredEventPayload[]>([]);

  const pushTimerFired = (raw: unknown): TimerFiredEventPayload | null => {
    const normalized = normalizeTimerFiredPayload(raw);
    if (!normalized) return null;
    const deduped = activeAlerts.value.filter((item) => item.id !== normalized.id);
    activeAlerts.value = [normalized, ...deduped].slice(0, MAX_VISIBLE_TIMER_ALERTS);
    return normalized;
  };

  const dismissTimerAlert = (id: string) => {
    activeAlerts.value = activeAlerts.value.filter((item) => item.id !== id);
  };

  const clearTimerAlerts = () => {
    activeAlerts.value = [];
  };

  return {
    activeAlerts,
    pushTimerFired,
    dismissTimerAlert,
    clearTimerAlerts,
  };
}
