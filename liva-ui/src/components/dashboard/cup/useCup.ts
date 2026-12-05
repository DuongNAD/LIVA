/**
 * useCup.ts — Quản lý Cốc Body Link qua các lệnh Tauri IPC của cửa sổ Dashboard
 * =============================================================================
 * Hợp đồng khớp `liva-native-core/src/commands/cup.rs` (PR #43 / M19 B6a) và
 * sự kiện thời gian thực `cup:status` (`liva-desktop/src-tauri/src/lib.rs`, M38 / D48):
 *   - `cup:status` (RPC + sự kiện Tauri `"cup:status"`)
 *   - `cup:pair_start` (`{ host? }` -> `PairingTicket` với `code`, `qrUri`, `expiresInSecs`)
 *   - `cup:pair_cancel`
 *   - `cup:unpair` (`{ deviceId }` hoặc `{ all: true }`)
 *
 * BẤT BIẾN BẢO MẬT (QD-BODYLINK / QD-BODYLINK-B6 / QD-BODYLINK-MUTED / D14 / D48):
 *   1. Tuyệt đối KHÔNG ghi `ticket.code`, `ticket.qrUri` hay đối tượng `ticket`
 *      ra `logger`, `console`, `localStorage`, `sessionStorage` hoặc bất kỳ nơi lưu nào.
 *   2. Tuyệt đối KHÔNG cung cấp lệnh bật/tắt mic của Cốc từ Dashboard — chỉ hiển thị
 *      trạng thái nhận một chiều từ phần cứng Cốc (`micMuted: boolean | null`).
 */
import { ref, onUnmounted } from 'vue';
import { detectPlatform } from '../../../platform';
import type { IPlatformAdapter } from '../../../platform/IPlatformAdapter';
import { logger } from '../../../utils/logger';

/** Tên sự kiện Tauri phát ảnh chụp `CupStatus` theo thứ tự FIFO (`CUP_STATUS_EVENT`, M38). */
export const CUP_STATUS_EVENT = 'cup:status';

export type CupMicStatusKind = 'listening' | 'muted' | 'unknown';

export interface PairedDeviceSummary {
  deviceId: string;
  deviceName: string;
  clientCertFingerprint: string;
  pairedAtMs: number;
}

export interface PresenceSnapshot {
  state: string;
  source: string;
  confidence: number | null;
  timestampMs: number;
}

export interface CupStatus {
  enabled: boolean;
  running: boolean;
  bindAddr: string | null;
  serverFingerprint: string | null;
  connected: boolean;
  activeDeviceId: string | null;
  activeDeviceName: string | null;
  pairingOpen: boolean;
  pairedDevices: PairedDeviceSummary[];
  lastPresence: PresenceSnapshot | null;
  /** `true` = Cốc đang tắt mic bằng nút đế; `false` = đang nghe; `null` = không rõ (cốc cũ/chưa nhận tin). */
  micMuted?: boolean | null;
  /** Số thứ tự đơn điệu (`>= 1`) của bản tin `0x22 MIC_STATUS` gần nhất trong phiên. */
  micMuteSeq?: number | null;
  /** Số thứ tự đơn điệu của ảnh chụp `CupStatus` dùng chống đua giữa RPC và sự kiện `"cup:status"`. */
  statusSeq?: number;
  startupError?: string | null;
}

export type CupStatusEventSubscriber = (
  handler: (payload: unknown) => void,
) => Promise<() => void> | (() => void);

export interface CupStatusSeqWatermarks {
  lastStatusSeq: number;
  lastMicMuteSeq: number;
}

export interface PairingTicket {
  code: string;
  qrUri: string;
  expiresInSecs: number;
  serverFingerprint: string;
  bindAddr: string;
}

export interface PairCancelResponse {
  cancelled: boolean;
  wasOpen: boolean;
}

export interface UnpairResponse {
  unpaired: boolean;
  removedDeviceIds: string[];
  disconnectedActive: boolean;
}

export interface UseCupOptions {
  platform?: IPlatformAdapter;
  now?: () => number;
  /** Cho phép tiêm bộ lắng nghe sự kiện `"cup:status"` trong unit test (mặc định dùng `@tauri-apps/api/event`). */
  subscribeStatusEvent?: CupStatusEventSubscriber;
}

/**
 * Suy ra 3 trạng thái micro của Cốc hiển thị trên Dashboard (`D48` / `QD-BODYLINK-MUTED`):
 * - `'muted'`: đang kết nối và `micMuted === true` ("Đang tắt mic");
 * - `'listening'`: đang kết nối và `micMuted === false` ("Đang nghe");
 * - `'unknown'`: chưa kết nối, hoặc `micMuted` là `null`/`undefined` (cốc đời cũ / chưa nhận `0x22`).
 *   Tuyệt đối KHÔNG suy `null`/`undefined` thành `'listening'`.
 */
export function deriveCupMicStatus(status: CupStatus | null | undefined): CupMicStatusKind {
  if (!status || !status.connected) return 'unknown';
  if (status.micMuted === true) return 'muted';
  if (status.micMuted === false) return 'listening';
  return 'unknown';
}

/** Chuẩn hoá bản tin `CupStatus` từ RPC hoặc sự kiện Tauri; trả `null` nếu payload không hợp lệ. */
export function normalizeCupStatus(raw: unknown): CupStatus | null {
  if (!raw || typeof raw !== 'object') return null;
  const obj = raw as Partial<CupStatus>;
  if (typeof obj.enabled !== 'boolean') return null;

  const micMuted = typeof obj.micMuted === 'boolean' ? obj.micMuted : null;
  const micMuteSeq =
    typeof obj.micMuteSeq === 'number' && Number.isFinite(obj.micMuteSeq) && obj.micMuteSeq >= 1
      ? Math.trunc(obj.micMuteSeq)
      : null;
  const statusSeq =
    typeof obj.statusSeq === 'number' && Number.isFinite(obj.statusSeq) && obj.statusSeq >= 0
      ? Math.trunc(obj.statusSeq)
      : 0;

  return {
    enabled: obj.enabled,
    running: Boolean(obj.running),
    bindAddr: typeof obj.bindAddr === 'string' ? obj.bindAddr : null,
    serverFingerprint: typeof obj.serverFingerprint === 'string' ? obj.serverFingerprint : null,
    connected: Boolean(obj.connected),
    activeDeviceId: typeof obj.activeDeviceId === 'string' ? obj.activeDeviceId : null,
    activeDeviceName: typeof obj.activeDeviceName === 'string' ? obj.activeDeviceName : null,
    pairingOpen: Boolean(obj.pairingOpen),
    pairedDevices: Array.isArray(obj.pairedDevices) ? obj.pairedDevices : [],
    lastPresence: obj.lastPresence ?? null,
    micMuted,
    micMuteSeq,
    statusSeq,
    startupError: typeof obj.startupError === 'string' ? obj.startupError : null,
  };
}

/**
 * Kiểm tra thứ tự đơn điệu (`statusSeq` và `micMuteSeq`) để loại bỏ ảnh chụp/sự kiện cũ tới trễ.
 * Trả `true` nếu `incoming` hợp lệ để cập nhật giao diện, `false` nếu phải bỏ qua.
 */
export function shouldAcceptCupStatusUpdate(
  current: CupStatus | null,
  incoming: CupStatus,
  watermarks: CupStatusSeqWatermarks,
  source: 'rpc' | 'event',
): boolean {
  const incomingStatusSeq = incoming.statusSeq ?? 0;
  const incomingMicSeq = incoming.micMuteSeq ?? null;

  // 1. Bỏ ảnh chụp có `statusSeq` cũ hơn mốc đã nhận (hoặc sự kiện `statusSeq === 0` sau khi đã có seq > 0)
  if (watermarks.lastStatusSeq > 0) {
    if (incomingStatusSeq > 0 && incomingStatusSeq < watermarks.lastStatusSeq) {
      return false;
    }
    if (source === 'event' && incomingStatusSeq === 0) {
      return false;
    }
  }

  // 2. Khi `statusSeq` không tăng (`incomingStatusSeq === 0` hoặc `<= lastStatusSeq`) trong cùng
  //    một phiên thiết bị đang kết nối: bỏ bản tin có `micMuteSeq` cũ hơn hoặc tụt về null.
  //    Ngược lại, khi `incomingStatusSeq > lastStatusSeq`, máy chủ M38 đã tuần tự hoá toàn cục dưới
  //    `status_emit_lock` và chặn `seq` cũ trong phiên bằng `MicMuteTracker`, nên ảnh chụp chắc chắn
  //    mới hơn (kể cả khi Cốc nối lại cùng `activeDeviceId` làm `micMuteSeq` khởi động lại từ 0/1
  //    mà sự kiện `connected: false` bị gộp do `Lagged` hoặc `onActivated -> loadStatus()`).
  const sameConnectedDevice =
    Boolean(current?.connected) &&
    incoming.connected &&
    (current?.activeDeviceId ?? null) === (incoming.activeDeviceId ?? null);
  const statusSeqAdvanced = incomingStatusSeq > watermarks.lastStatusSeq;

  if (sameConnectedDevice && watermarks.lastMicMuteSeq > 0 && !statusSeqAdvanced) {
    if (incomingMicSeq !== null && incomingMicSeq < watermarks.lastMicMuteSeq) {
      return false;
    }
    if (incomingMicSeq === null) {
      return false;
    }
  }

  // 3. Sự kiện trùng đúng cả `statusSeq` lẫn `micMuteSeq` và `micMuted`: bỏ qua tránh cập nhật dư
  if (
    source === 'event' &&
    watermarks.lastStatusSeq > 0 &&
    incomingStatusSeq === watermarks.lastStatusSeq &&
    incomingMicSeq === (current?.micMuteSeq ?? null) &&
    (incoming.micMuted ?? null) === (current?.micMuted ?? null) &&
    incoming.connected === Boolean(current?.connected)
  ) {
    return false;
  }

  return true;
}

export function formatCountdown(seconds: number): string {
  const safe = Math.max(0, Math.floor(seconds));
  const mins = Math.floor(safe / 60);
  const secs = safe % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}

export function shortFingerprint(fp: string | null | undefined): string {
  if (!fp) return '—';
  const clean = fp.trim();
  if (clean.length <= 16) return clean;
  return `${clean.slice(0, 8)}…${clean.slice(-8)}`;
}

const errorText = (e: unknown): string => (e instanceof Error ? e.message : String(e));

export function useCup(options: UseCupOptions = {}) {
  let platformInstance: IPlatformAdapter | null = options.platform ?? null;
  const nowFn = options.now ?? (() => Date.now());

  const ipc = (command: string, payload: Record<string, unknown>): Promise<unknown> => {
    platformInstance ??= detectPlatform();
    return platformInstance.invokeBackend('native_ipc_call', { command, payload });
  };

  const status = ref<CupStatus | null>(null);
  const loading = ref(false);
  const error = ref<string | null>(null);
  const actionError = ref<string | null>(null);
  const busyAction = ref<string | null>(null);

  // Vé ghép đôi chỉ sống trong bộ nhớ phiên hiện tại; tự xoá khi hết hạn / huỷ / unmount.
  const ticket = ref<PairingTicket | null>(null);
  const remainingSecs = ref(0);
  let expiresAtMs = 0;
  let countdownTimer: ReturnType<typeof setInterval> | null = null;
  let loadSeq = 0;
  const seqWatermarks: CupStatusSeqWatermarks = {
    lastStatusSeq: 0,
    lastMicMuteSeq: 0,
  };
  let statusEventUnlisten: (() => void) | null = null;
  let statusSubscriptionStarted = false;
  let isDisposed = false;

  const applyStatusSnapshot = (raw: unknown, source: 'rpc' | 'event'): boolean => {
    const normalized = normalizeCupStatus(raw);
    if (!normalized) {
      if (source === 'rpc') {
        status.value = null;
      }
      return false;
    }

    if (!shouldAcceptCupStatusUpdate(status.value, normalized, seqWatermarks, source)) {
      return false;
    }

    const prevDeviceId = status.value?.activeDeviceId ?? null;
    const prevConnected = Boolean(status.value?.connected);
    const nextStatusSeq = normalized.statusSeq ?? 0;
    const nextMicSeq = normalized.micMuteSeq ?? null;

    const advancedStatusSeq = nextStatusSeq > seqWatermarks.lastStatusSeq;
    if (advancedStatusSeq) {
      seqWatermarks.lastStatusSeq = nextStatusSeq;
    }
    if (!normalized.connected) {
      seqWatermarks.lastMicMuteSeq = 0;
    } else if (
      !prevConnected ||
      prevDeviceId !== (normalized.activeDeviceId ?? null) ||
      advancedStatusSeq
    ) {
      seqWatermarks.lastMicMuteSeq = nextMicSeq ?? 0;
    } else if (nextMicSeq !== null && nextMicSeq > seqWatermarks.lastMicMuteSeq) {
      seqWatermarks.lastMicMuteSeq = nextMicSeq;
    }

    status.value = normalized;
    if (!normalized.pairingOpen && ticket.value) {
      clearTicket();
    }
    return true;
  };

  const subscribeStatusEvents = async (): Promise<void> => {
    if (isDisposed || statusSubscriptionStarted) return;
    statusSubscriptionStarted = true;

    const handlePayload = (payload: unknown) => {
      if (isDisposed) return;
      applyStatusSnapshot(payload, 'event');
    };

    try {
      let unlisten: (() => void) | null = null;
      if (options.subscribeStatusEvent) {
        unlisten = await options.subscribeStatusEvent(handlePayload);
      } else {
        platformInstance ??= detectPlatform();
        if (platformInstance.platformName === 'tauri') {
          const { listen } = await import('@tauri-apps/api/event');
          unlisten = await listen(CUP_STATUS_EVENT, (ev: { payload: unknown }) => {
            handlePayload(ev.payload);
          });
        }
      }

      if (isDisposed) {
        if (unlisten) {
          Promise.resolve()
            .then(() => unlisten?.())
            .catch((err) => {
              logger.warn('[useCup] Lỗi huỷ đăng ký cup:status:', err);
            });
        }
        return;
      }
      statusEventUnlisten = unlisten;
    } catch (err) {
      statusSubscriptionStarted = false;
      logger.warn('[useCup] Không đăng ký được sự kiện cup:status:', err);
    }
  };

  const clearTicket = () => {
    ticket.value = null;
    remainingSecs.value = 0;
    expiresAtMs = 0;
    if (countdownTimer !== null) {
      clearInterval(countdownTimer);
      countdownTimer = null;
    }
  };

  const tickCountdown = () => {
    if (!ticket.value) {
      clearTicket();
      return;
    }
    const left = Math.ceil((expiresAtMs - nowFn()) / 1000);
    if (left <= 0) {
      clearTicket();
    } else {
      remainingSecs.value = left;
    }
  };

  const startCountdown = (ttlSecs: number) => {
    if (countdownTimer !== null) {
      clearInterval(countdownTimer);
      countdownTimer = null;
    }
    const safeTtl = Math.max(0, Math.floor(ttlSecs));
    if (safeTtl <= 0) {
      clearTicket();
      return;
    }
    expiresAtMs = nowFn() + safeTtl * 1000;
    remainingSecs.value = safeTtl;
    countdownTimer = setInterval(tickCountdown, 1000);
  };

  const loadStatus = async (): Promise<void> => {
    const seq = ++loadSeq;
    loading.value = true;
    error.value = null;
    try {
      const res = (await ipc('cup:status', {})) as CupStatus | null;
      if (seq !== loadSeq) return;
      applyStatusSnapshot(res, 'rpc');
    } catch (e) {
      if (seq !== loadSeq) return;
      error.value = errorText(e);
    } finally {
      if (seq === loadSeq) loading.value = false;
    }
  };

  const startPairing = async (host?: string): Promise<boolean> => {
    actionError.value = null;
    busyAction.value = 'pair_start';
    try {
      const trimmedHost = host?.trim();
      const payload: Record<string, unknown> = trimmedHost ? { host: trimmedHost } : {};
      const res = (await ipc('cup:pair_start', payload)) as PairingTicket | null;
      if (!res || typeof res.code !== 'string' || typeof res.qrUri !== 'string') {
        throw new Error('Phản hồi ghép đôi không hợp lệ');
      }
      ticket.value = {
        code: res.code,
        qrUri: res.qrUri,
        expiresInSecs: typeof res.expiresInSecs === 'number' ? res.expiresInSecs : 120,
        serverFingerprint: res.serverFingerprint ?? '',
        bindAddr: res.bindAddr ?? '',
      };
      startCountdown(ticket.value.expiresInSecs);
      if (status.value) {
        status.value = { ...status.value, pairingOpen: true };
      }
      return true;
    } catch (e) {
      actionError.value = errorText(e);
      clearTicket();
      return false;
    } finally {
      busyAction.value = null;
    }
  };

  const cancelPairing = async (): Promise<boolean> => {
    actionError.value = null;
    busyAction.value = 'pair_cancel';
    try {
      await ipc('cup:pair_cancel', {});
      clearTicket();
      if (status.value) {
        status.value = { ...status.value, pairingOpen: false };
      }
      return true;
    } catch (e) {
      actionError.value = errorText(e);
      return false;
    } finally {
      busyAction.value = null;
    }
  };

  const unpairDevice = async (deviceId: string): Promise<boolean> => {
    const cleanId = deviceId.trim();
    if (!cleanId) return false;
    actionError.value = null;
    busyAction.value = `unpair:${cleanId}`;
    try {
      await ipc('cup:unpair', { deviceId: cleanId });
      await loadStatus();
      return true;
    } catch (e) {
      actionError.value = errorText(e);
      return false;
    } finally {
      busyAction.value = null;
    }
  };

  const unpairAll = async (): Promise<boolean> => {
    actionError.value = null;
    busyAction.value = 'unpair:all';
    try {
      await ipc('cup:unpair', { all: true });
      clearTicket();
      await loadStatus();
      return true;
    } catch (e) {
      actionError.value = errorText(e);
      return false;
    } finally {
      busyAction.value = null;
    }
  };

  const stopStatusEvents = () => {
    if (statusEventUnlisten) {
      const fn = statusEventUnlisten;
      statusEventUnlisten = null;
      Promise.resolve()
        .then(() => fn())
        .catch((err) => {
          logger.warn('[useCup] Lỗi huỷ đăng ký cup:status:', err);
        });
    }
  };

  onUnmounted(() => {
    isDisposed = true;
    stopStatusEvents();
    clearTicket();
  });

  return {
    status,
    loading,
    error,
    actionError,
    busyAction,
    ticket,
    remainingSecs,
    loadStatus,
    subscribeStatusEvents,
    applyStatusEvent: (payload: unknown) => applyStatusSnapshot(payload, 'event'),
    startPairing,
    cancelPairing,
    unpairDevice,
    unpairAll,
    clearTicket,
  };
}
