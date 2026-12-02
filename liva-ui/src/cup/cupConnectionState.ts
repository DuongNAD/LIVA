/**
 * cupConnectionState.ts — Suy diễn trạng thái hiển thị & chế độ ngủ của trang Cốc (D20)
 * ======================================================================================
 * Gộp trạng thái WebSocket loopback (`CupConnectionState`) và trạng thái cầu nối Body Link
 * (`CupControlStatusInbound`) thành 4 nhóm hiển thị rõ ràng:
 *   - `connecting`    (Đang nối)
 *   - `reconnecting`  (Nối lại)
 *   - `unpaired`      (Chưa ghép đôi)
 *   - `connected`     (Đã nối · Đã ghép đôi)
 *
 * Quy tắc ngủ (GĐ5): khi mất kết nối với LIVA (`reconnecting` hoặc mất WebSocket cầu nối),
 * `isSleeping = true` để nhân vật "ngủ" và màn tối dần; tự tỉnh (`isSleeping = false`) khi nối lại.
 */
import type { CupConnectionState, CupControlStatusInbound } from './CupTransport';

export type CupUiConnectionState = 'connecting' | 'reconnecting' | 'unpaired' | 'connected';

export interface CupUiStateSnapshot {
  connectionState: CupUiConnectionState;
  paired: boolean;
  isSleeping: boolean;
  connectionLabel: string;
  pairedLabel: string;
  reconnectDetail: string | null;
}

export function deriveCupUiState(
  transportState: CupConnectionState,
  bridgeStatus: CupControlStatusInbound | null,
  hasEverConnected: boolean,
  connectFailed = false,
): CupUiStateSnapshot {
  const paired = bridgeStatus?.paired ?? false;
  const pairedLabel = paired ? 'Đã ghép đôi' : 'Chưa ghép đôi';

  // Trước khi lượt kết nối đầu tiên bắt đầu/thất bại: hiển thị đang nối, chưa ngủ.
  if (transportState === 'disconnected' && !hasEverConnected && !connectFailed && !bridgeStatus) {
    return {
      connectionState: 'connecting',
      paired: false,
      isSleeping: false,
      connectionLabel: 'Đang nối…',
      pairedLabel: 'Chưa ghép đôi',
      reconnectDetail: null,
    };
  }

  // Mất kênh cầu nối cục bộ sau khi đã từng nối hoặc kết nối đầu tiên thất bại
  if (transportState === 'disconnected') {
    if (bridgeStatus && !bridgeStatus.paired) {
      return {
        connectionState: 'unpaired',
        paired: false,
        isSleeping: true,
        connectionLabel: 'Chưa ghép đôi',
        pairedLabel: 'Chưa ghép đôi',
        reconnectDetail: null,
      };
    }
    return {
      connectionState: hasEverConnected || paired ? 'reconnecting' : 'reconnecting',
      paired,
      isSleeping: true,
      connectionLabel: hasEverConnected || paired ? 'Đang nối lại…' : 'Mất kết nối LIVA',
      pairedLabel,
      reconnectDetail: null,
    };
  }

  if (transportState === 'connecting' || !bridgeStatus) {
    return {
      connectionState: 'connecting',
      paired,
      isSleeping: false,
      connectionLabel: 'Đang nối…',
      pairedLabel,
      reconnectDetail: null,
    };
  }

  if (!bridgeStatus.paired || bridgeStatus.connection === 'unpaired' || bridgeStatus.connection === 'pairing') {
    return {
      connectionState: 'unpaired',
      paired: false,
      isSleeping: false,
      connectionLabel: bridgeStatus.connection === 'pairing' ? 'Đang ghép đôi…' : 'Chưa ghép đôi',
      pairedLabel: 'Chưa ghép đôi',
      reconnectDetail: null,
    };
  }

  if (bridgeStatus.connection === 'reconnecting') {
    const attempt = typeof bridgeStatus.attempt === 'number' && bridgeStatus.attempt > 0
      ? `Lần thử #${bridgeStatus.attempt}`
      : null;
    return {
      connectionState: 'reconnecting',
      paired: true,
      isSleeping: true,
      connectionLabel: 'Đang nối lại…',
      pairedLabel: 'Đã ghép đôi',
      reconnectDetail: attempt,
    };
  }

  if (bridgeStatus.connection === 'connecting') {
    return {
      connectionState: 'connecting',
      paired: true,
      isSleeping: false,
      connectionLabel: 'Đang nối…',
      pairedLabel: 'Đã ghép đôi',
      reconnectDetail: null,
    };
  }

  return {
    connectionState: 'connected',
    paired: true,
    isSleeping: false,
    connectionLabel: 'Đã nối LIVA',
    pairedLabel: 'Đã ghép đôi',
    reconnectDetail: null,
  };
}
