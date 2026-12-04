/**
 * cupInfoPanel.ts — Logic đèn báo "đang nghe", ảnh chụp thông tin Cốc & bộ nhận cử chỉ mở bảng thông tin (D27)
 * =============================================================================================================
 * 1. `deriveCupListeningIndicator`: suy diễn trạng thái đèn báo trên màn khi mic mở (`micMode === 'talking'`)
 *    hoặc LIVA báo `STATE: listening` (tắt hẳn khi ngủ hoặc tắt mic).
 * 2. `buildCupInfoSnapshot`: gom IP, trạng thái ghép đôi, kết nối và phiên bản cho trang thông tin nhỏ;
 *    lọc sạch query/hash/token để tuyệt đối không làm lộ bí mật lên giao diện.
 * 3. `CupInfoGestureDetector`: nhận cử chỉ vuốt từ mép trên xuống để mở, vuốt lên để đóng, và chạm 3 lần
 *    vào thanh trạng thái trên cùng để bật/tắt bảng thông tin trên màn cảm ứng không có bàn phím.
 */
import {
  PROTOCOL_VERSION_MAJOR,
  PROTOCOL_VERSION_MINOR,
  type BrainState,
} from './bodyLinkCodec';
import type { CupControlStatusInbound } from './CupTransport';
import type { CupUiConnectionState, CupUiStateSnapshot } from './cupConnectionState';
import type { CupMicMode } from './cupTalkButton';

export const CUP_APP_VERSION = '1.0.0';
export const CUP_PROTOCOL_VERSION = `Body Link v${PROTOCOL_VERSION_MAJOR}.${PROTOCOL_VERSION_MINOR}`;

export interface CupListeningIndicatorInput {
  micMode: CupMicMode;
  brainState: BrainState | null;
  isSleeping: boolean;
  connectionState: CupUiConnectionState;
}

export interface CupListeningIndicatorSnapshot {
  /** True khi đèn báo "đang nghe" trên màn hình phải sáng. */
  active: boolean;
  /** True khi micro trên Cốc đang mở chủ động (`micMode === 'talking'` và không ngủ). */
  micOpen: boolean;
  /** Nguồn kích hoạt đèn báo. */
  source: 'mic' | 'brain' | 'off';
  label: string;
  detail: string;
}

export function deriveCupListeningIndicator(
  input: CupListeningIndicatorInput,
): CupListeningIndicatorSnapshot {
  if (input.isSleeping || input.micMode === 'muted') {
    return {
      active: false,
      micOpen: false,
      source: 'off',
      label: '',
      detail: '',
    };
  }

  if (input.micMode === 'talking') {
    const waitingReconnect = input.connectionState !== 'connected';
    return {
      active: true,
      micOpen: true,
      source: 'mic',
      label: 'Đang nghe',
      detail: waitingReconnect ? 'Mic đang mở · chờ nối LIVA' : 'Mic đang mở',
    };
  }

  if (input.brainState === 'listening' && input.connectionState === 'connected') {
    return {
      active: true,
      micOpen: false,
      source: 'brain',
      label: 'Đang nghe',
      detail: 'Lyra đang lắng nghe',
    };
  }

  return {
    active: false,
    micOpen: false,
    source: 'off',
    label: '',
    detail: '',
  };
}

export interface CupInfoSnapshotInput {
  bridgeStatus: CupControlStatusInbound | null;
  uiState: CupUiStateSnapshot;
  cupHost?: string | null;
  appVersion?: string;
  protocolVersion?: string;
}

export interface CupInfoSnapshot {
  /** Địa chỉ IP/host:port máy chủ LIVA mà Cốc đang nối (không chứa token/query). */
  serverEndpoint: string;
  /** Địa chỉ phục vụ trang Cốc cục bộ (IP/host:port đã lọc sạch query/token). */
  cupAddress: string;
  /** Trạng thái ghép đôi hiển thị tiếng Việt. */
  pairingLabel: string;
  /** Đã ghép đôi hay chưa. */
  paired: boolean;
  /** Trạng thái kết nối hiện tại (kèm lượt thử nếu đang nối lại). */
  connectionLabel: string;
  /** Mã định danh rút gọn chứng chỉ máy chủ (nếu có). */
  serverFingerprintShort: string | null;
  /** Phiên bản ứng dụng trang Cốc. */
  appVersion: string;
  /** Phiên bản giao thức Body Link. */
  protocolVersion: string;
}

/** Lọc sạch thông tin đăng nhập, query string (`?token=...`) và fragment trước khi hiển thị địa chỉ. */
export function sanitizeHostDisplay(raw: string | null | undefined): string {
  const trimmed = (raw ?? '').trim();
  if (!trimmed) return 'Không xác định';

  if (trimmed.includes('://')) {
    try {
      const parsed = new URL(trimmed);
      return parsed.host || parsed.hostname || 'Không xác định';
    } catch {
      // Rơi xuống nhánh tách ký tự thô bên dưới
    }
  }

  const withoutQueryOrHash = trimmed.split(/[?#]/, 1)[0] ?? '';
  const withoutUserInfo = withoutQueryOrHash.includes('@')
    ? withoutQueryOrHash.slice(withoutQueryOrHash.lastIndexOf('@') + 1)
    : withoutQueryOrHash;
  const hostOnly = withoutUserInfo.split('/', 1)[0]?.trim() ?? '';
  return hostOnly || 'Không xác định';
}

export function formatShortFingerprint(raw: string | null | undefined): string | null {
  const cleaned = (raw ?? '').replace(/[^A-Za-z0-9:]/g, '').trim();
  if (!cleaned) return null;
  if (cleaned.length <= 14) return cleaned;
  return `${cleaned.slice(0, 8)}…${cleaned.slice(-4)}`;
}

export function buildCupInfoSnapshot(input: CupInfoSnapshotInput): CupInfoSnapshot {
  const hostRaw = input.bridgeStatus?.server_host?.trim() ?? '';
  const port = input.bridgeStatus?.server_port;
  let serverEndpoint = 'Chưa có IP máy chủ';
  if (hostRaw) {
    const cleanHost = sanitizeHostDisplay(hostRaw);
    serverEndpoint =
      typeof port === 'number' && Number.isInteger(port) && port > 0 && !cleanHost.includes(':')
        ? `${cleanHost}:${port}`
        : cleanHost;
  }

  let pairingLabel = input.uiState.pairedLabel;
  if (input.bridgeStatus?.connection === 'pairing') {
    pairingLabel = 'Đang ghép đôi…';
  }

  const connectionLabel = input.uiState.reconnectDetail
    ? `${input.uiState.connectionLabel} (${input.uiState.reconnectDetail})`
    : input.uiState.connectionLabel;

  return {
    serverEndpoint,
    cupAddress: sanitizeHostDisplay(input.cupHost),
    pairingLabel,
    paired: input.uiState.paired,
    connectionLabel,
    serverFingerprintShort: formatShortFingerprint(input.bridgeStatus?.server_fp),
    appVersion: (input.appVersion ?? CUP_APP_VERSION).trim() || CUP_APP_VERSION,
    protocolVersion: (input.protocolVersion ?? CUP_PROTOCOL_VERSION).trim() || CUP_PROTOCOL_VERSION,
  };
}

export const INFO_SWIPE_TOP_ZONE_PX = 96;
export const INFO_SWIPE_MIN_DISTANCE_PX = 64;
export const INFO_SWIPE_MAX_HORIZONTAL_DRIFT_PX = 80;
export const INFO_TRIPLE_TAP_WINDOW_MS = 900;

export interface CupInfoGestureOptions {
  topZonePx?: number;
  minSwipeDistancePx?: number;
  maxHorizontalDriftPx?: number;
  tripleTapWindowMs?: number;
  now?: () => number;
}

export type CupInfoGestureAction = 'open' | 'close' | 'toggle' | null;

export interface GesturePoint {
  x: number;
  y: number;
}

export class CupInfoGestureDetector {
  private readonly topZonePx: number;
  private readonly minSwipeDistancePx: number;
  private readonly maxHorizontalDriftPx: number;
  private readonly tripleTapWindowMs: number;
  private readonly now: () => number;

  private activeStart: GesturePoint | null = null;
  private tapTimestamps: number[] = [];

  constructor(options: CupInfoGestureOptions = {}) {
    this.topZonePx = options.topZonePx ?? INFO_SWIPE_TOP_ZONE_PX;
    this.minSwipeDistancePx = options.minSwipeDistancePx ?? INFO_SWIPE_MIN_DISTANCE_PX;
    this.maxHorizontalDriftPx = options.maxHorizontalDriftPx ?? INFO_SWIPE_MAX_HORIZONTAL_DRIFT_PX;
    this.tripleTapWindowMs = options.tripleTapWindowMs ?? INFO_TRIPLE_TAP_WINDOW_MS;
    this.now = options.now ?? (() => Date.now());
  }

  beginSwipe(point: GesturePoint): void {
    this.activeStart = { x: point.x, y: point.y };
  }

  cancelSwipe(): void {
    this.activeStart = null;
  }

  /** Kết thúc vuốt: vuốt xuống từ vùng mép trên mở bảng thông tin; vuốt lên khi đang mở sẽ đóng. */
  endSwipe(point: GesturePoint, isInfoOpen: boolean): CupInfoGestureAction {
    const start = this.activeStart;
    this.activeStart = null;
    if (!start) return null;

    const dx = point.x - start.x;
    const dy = point.y - start.y;
    if (Math.abs(dx) > this.maxHorizontalDriftPx) {
      return null;
    }

    if (!isInfoOpen && start.y <= this.topZonePx && dy >= this.minSwipeDistancePx) {
      return 'open';
    }

    if (isInfoOpen && dy <= -this.minSwipeDistancePx) {
      return 'close';
    }

    return null;
  }

  /** Chạm nhanh 3 lần vào thanh trạng thái trên cùng trong cửa sổ thời gian để bật/tắt bảng thông tin. */
  recordTopTap(): CupInfoGestureAction {
    const ts = this.now();
    this.tapTimestamps = this.tapTimestamps.filter((t) => ts - t <= this.tripleTapWindowMs);
    this.tapTimestamps.push(ts);
    if (this.tapTimestamps.length >= 3) {
      this.tapTimestamps = [];
      return 'toggle';
    }
    return null;
  }

  reset(): void {
    this.activeStart = null;
    this.tapTimestamps = [];
  }
}

/** Xác định phím tắt mở/đóng trang thông tin (`I`, `F1` để bật/tắt; `Escape` để đóng). */
export function resolveInfoShortcutAction(
  event: Pick<KeyboardEvent, 'code' | 'key' | 'ctrlKey' | 'metaKey' | 'altKey' | 'repeat'>,
  isInfoOpen: boolean,
): CupInfoGestureAction {
  if (event.repeat || event.ctrlKey || event.metaKey || event.altKey) {
    return null;
  }
  if (event.code === 'Escape' || event.key === 'Escape') {
    return isInfoOpen ? 'close' : null;
  }
  if (event.code === 'KeyI' || event.code === 'F1') {
    return 'toggle';
  }
  return null;
}
