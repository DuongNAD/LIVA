/**
 * useCup.ts — Quản lý Cốc Body Link qua các lệnh Tauri IPC của cửa sổ Dashboard
 * =============================================================================
 * Hợp đồng khớp `liva-native-core/src/commands/cup.rs` (PR #43 / M19 B6a):
 *   - `cup:status`
 *   - `cup:pair_start` (`{ host? }` -> `PairingTicket` với `code`, `qrUri`, `expiresInSecs`)
 *   - `cup:pair_cancel`
 *   - `cup:unpair` (`{ deviceId }` hoặc `{ all: true }`)
 *
 * BẤT BIẾN BẢO MẬT (QD-BODYLINK / QD-BODYLINK-B6 / D14):
 *   Tuyệt đối KHÔNG ghi `ticket.code`, `ticket.qrUri` hay đối tượng `ticket`
 *   ra `logger`, `console`, `localStorage`, `sessionStorage` hoặc bất kỳ nơi lưu nào.
 */
import { ref, onUnmounted } from 'vue';
import { detectPlatform } from '../../../platform';
import type { IPlatformAdapter } from '../../../platform/IPlatformAdapter';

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
  startupError?: string | null;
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
      if (!res || typeof res !== 'object' || typeof res.enabled !== 'boolean') {
        status.value = null;
        return;
      }
      status.value = {
        ...res,
        pairedDevices: Array.isArray(res.pairedDevices) ? res.pairedDevices : [],
      };
      if (!res.pairingOpen && ticket.value) {
        clearTicket();
      }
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

  onUnmounted(() => {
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
    startPairing,
    cancelPairing,
    unpairDevice,
    unpairAll,
    clearTicket,
  };
}
