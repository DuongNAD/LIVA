/**
 * CupTransport.ts — Giao tiếp WebSocket loopback tới `liva-cup-bridge` + bản giả test
 * ====================================================================================
 * Theo QD-CUP-CLIENT (bổ sung 02/12/2026):
 * - Cầu nối phục vụ trang tại `http://127.0.0.1:9444/cup.html` và chèn token vào `<meta name="liva-cup-token">`.
 * - Trang mở `new WebSocket('ws://127.0.0.1:9444/ws', ['liva-cup-v1', 'liva-token.' + token])`;
 *   tuyệt đối không đặt token trong URL hay tin JSON đầu tiên.
 * - Khung binary chuyển nguyên vẹn chuẩn Body Link v1 (`bodyLinkCodec.ts`); chiều web → LIVA
 *   chỉ được phép gửi `mic_in`, `ack_playing`, `presence`, `mcp_message`.
 * - Khung text JSON dùng cho kênh điều khiển nhỏ giữa bridge và trang web.
 */

import {
  decodeEnvelope,
  encodeEnvelope,
  type BodyLinkEnvelope,
  type BodyLinkMessage,
} from './bodyLinkCodec';

export const DEFAULT_CUP_BRIDGE_WS_URL = 'ws://127.0.0.1:9444/ws';
export const CUP_WS_SUBPROTOCOL = 'liva-cup-v1';
export const CUP_WS_TOKEN_SUBPROTOCOL_PREFIX = 'liva-token.';
export const CUP_SESSION_TOKEN_META_NAME = 'liva-cup-token';

export const WEB_TO_LIVA_ALLOWED_FRAME_TYPES: ReadonlySet<BodyLinkMessage['type']> = new Set([
  'mic_in',
  'ack_playing',
  'presence',
  'mcp_message',
]);

const OUTBOUND_CONTROL_TYPES = new Set([
  'get_status',
  'pair_begin',
  'pair_submit',
  'pair_cancel',
  'unpair',
  'reconnect',
  'mcp_ui_response',
]);

export const CUP_MCP_UI_ACTIONS = [
  'set_expression',
  'camera_notice',
  'capture_frame',
  'get_ui_status',
] as const;

export type CupMcpUiAction = (typeof CUP_MCP_UI_ACTIONS)[number];

const CUP_MCP_UI_ACTION_SET: ReadonlySet<string> = new Set(CUP_MCP_UI_ACTIONS);

const TOKEN_SAFE_SUBPROTOCOL_RE = /^[A-Za-z0-9._~-]+$/;

export type CupConnectionState = 'disconnected' | 'connecting' | 'connected';

export type CupBridgeConnectionStatus =
  | 'unpaired'
  | 'connecting'
  | 'connected'
  | 'reconnecting'
  | 'pairing';

export interface CupControlStatusInbound {
  type: 'status';
  connection: CupBridgeConnectionStatus;
  paired: boolean;
  server_host?: string | null;
  server_port?: number | null;
  server_fp?: string | null;
  attempt?: number;
  backoff_ms?: number;
  mic_muted?: boolean;
}

export interface CupControlPairingResultInbound {
  type: 'pairing_result';
  ok: boolean;
  device_id?: string | null;
  server_fp?: string | null;
  error_code?: string | null;
  message?: string | null;
}

export interface CupControlErrorInbound {
  type: 'error';
  code: string;
  message: string;
  fatal?: boolean;
}

/** Lệnh uỷ quyền MCP từ `liva-cup-bridge` xuống `cup.html` (`QD-D21-CUP-MCP` Phương án C). */
export interface CupControlMcpUiRequestInbound {
  type: 'mcp_ui_request';
  req_id: string;
  action: CupMcpUiAction;
  params?: Record<string, unknown>;
}

export type CupControlInbound =
  | CupControlStatusInbound
  | CupControlPairingResultInbound
  | CupControlErrorInbound
  | CupControlMcpUiRequestInbound;

/** Hồi âm uỷ quyền MCP từ `cup.html` gửi trả `liva-cup-bridge` (`QD-D21-CUP-MCP` Phương án C). */
export interface CupControlMcpUiResponseOutbound {
  type: 'mcp_ui_response';
  req_id: string;
  ok: boolean;
  result?: Record<string, unknown>;
  error?: string;
  error_code?: string;
}

export type CupControlOutbound =
  | { type: 'get_status' }
  | { type: 'pair_begin' }
  | { type: 'pair_submit'; host: string; port: number; code: string; server_fp?: string }
  | { type: 'pair_cancel' }
  | { type: 'unpair' }
  | { type: 'reconnect' }
  | CupControlMcpUiResponseOutbound;

export type Unsubscribe = () => void;

export interface CupTransport {
  readonly state: CupConnectionState;
  connect(): Promise<void>;
  disconnect(): void;
  sendFrame(seqId: number, message: BodyLinkMessage): void;
  sendControl(message: CupControlOutbound): void;
  onEnvelope(handler: (envelope: BodyLinkEnvelope) => void): Unsubscribe;
  onControl(handler: (message: CupControlInbound) => void): Unsubscribe;
  onStateChange(handler: (state: CupConnectionState) => void): Unsubscribe;
  onError(handler: (error: Error) => void): Unsubscribe;
}

export interface WebSocketCupTransportOptions {
  /** URL WebSocket cầu nối cục bộ (mặc định `ws://127.0.0.1:9444/ws`). */
  url?: string;
  /** Token phiên ngẫu nhiên do `liva-cup-bridge` chèn qua `<meta name="liva-cup-token">`. */
  token?: string;
  /** Tiêm constructor WebSocket khi chạy unit test ngoài trình duyệt. */
  webSocketFactory?: (url: string, protocols: string[]) => WebSocket;
}

export interface ReadCupSessionTokenOptions {
  doc?: Document | null;
  isDev?: boolean;
  devToken?: string;
}

const LOOPBACK_HOSTS = new Set(['127.0.0.1', 'localhost', '::1', '[::1]']);

/** Đọc token phiên từ `<meta name="liva-cup-token">` (chỉ fallback dev env khi `isDev === true`). */
export function readCupSessionToken(options: ReadCupSessionTokenOptions = {}): string {
  const doc = options.doc ?? (typeof document !== 'undefined' ? document : null);
  if (doc) {
    const meta = doc.querySelector(`meta[name="${CUP_SESSION_TOKEN_META_NAME}"]`);
    const metaValue = meta?.getAttribute('content')?.trim() ?? '';
    if (metaValue.length > 0) {
      return metaValue;
    }
  }
  if (options.isDev === true && typeof options.devToken === 'string') {
    const devValue = options.devToken.trim();
    if (devValue.length > 0) {
      return devValue;
    }
  }
  return '';
}

/** Tạo danh sách Sec-WebSocket-Protocol `['liva-cup-v1', 'liva-token.<hex>']`. */
export function buildCupWebSocketProtocols(token: string): [string, string] {
  const trimmed = token.trim();
  if (trimmed.length === 0) {
    throw new Error('Thiếu token phiên liva-cup-token');
  }
  if (!TOKEN_SAFE_SUBPROTOCOL_RE.test(trimmed)) {
    throw new Error('Token phiên liva-cup-token chứa ký tự không hợp lệ cho Sec-WebSocket-Protocol');
  }
  return [CUP_WS_SUBPROTOCOL, `${CUP_WS_TOKEN_SUBPROTOCOL_PREFIX}${trimmed}`];
}

/** Chỉ cho phép kết nối `ws:`/`wss:` trên địa chỉ loopback và cấm đặt token trong URL. */
export function validateLoopbackWsUrl(rawUrl: string): URL {
  let parsed: URL;
  try {
    parsed = new URL(rawUrl);
  } catch {
    throw new Error(`URL WebSocket không hợp lệ: ${rawUrl}`);
  }
  if (parsed.protocol !== 'ws:' && parsed.protocol !== 'wss:') {
    throw new Error(`Giao thức không hợp lệ cho CupTransport: ${parsed.protocol}`);
  }
  if (!LOOPBACK_HOSTS.has(parsed.hostname.toLowerCase())) {
    throw new Error(`CupTransport chỉ cho phép địa chỉ loopback (nhận '${parsed.hostname}')`);
  }
  if (parsed.searchParams.has('token')) {
    throw new Error('Không được đặt token phiên trong URL WebSocket (chỉ dùng subprotocol liva-token.<hex>)');
  }
  return parsed;
}

/** Kiểm tra khung Body Link chiều web → LIVA thuộc allowlist của cầu nối. */
export function assertWebOutboundFrameAllowed(message: BodyLinkMessage): void {
  if (!WEB_TO_LIVA_ALLOWED_FRAME_TYPES.has(message.type)) {
    throw new Error(
      `Loại khung '${message.type}' không được phép gửi chiều web → LIVA (chỉ cho mic_in, ack_playing, presence, mcp_message)`
    );
  }
}

/** Kiểm tra thông điệp JSON điều khiển từ cầu nối khớp schema `QD-CUP-CLIENT` & `QD-D21-CUP-MCP`. */
export function isCupControlInbound(value: unknown): value is CupControlInbound {
  if (!value || typeof value !== 'object') return false;
  const obj = value as Record<string, unknown>;
  switch (obj.type) {
    case 'status':
      return (
        typeof obj.connection === 'string' &&
        typeof obj.paired === 'boolean' &&
        (obj.mic_muted === undefined || typeof obj.mic_muted === 'boolean')
      );
    case 'pairing_result':
      return typeof obj.ok === 'boolean';
    case 'error':
      return typeof obj.code === 'string' && typeof obj.message === 'string';
    case 'mcp_ui_request': {
      const validReqId =
        typeof obj.req_id === 'string' &&
        obj.req_id.trim().length > 0 &&
        obj.req_id.length <= 128;
      const validAction = typeof obj.action === 'string' && CUP_MCP_UI_ACTION_SET.has(obj.action);
      const validParams =
        obj.params === undefined ||
        (obj.params !== null && typeof obj.params === 'object' && !Array.isArray(obj.params));
      return validReqId && validAction && validParams;
    }
    default:
      return false;
  }
}

/** Kiểm tra thông điệp JSON điều khiển chiều web → cầu nối khớp schema `QD-CUP-CLIENT` & `QD-D21-CUP-MCP`. */
export function assertCupControlOutboundValid(message: CupControlOutbound): void {
  if (!message || typeof message !== 'object' || !OUTBOUND_CONTROL_TYPES.has(message.type)) {
    throw new Error(
      `Lệnh control '${String((message as { type?: unknown } | null)?.type)}' không hợp lệ`
    );
  }
  if (message.type === 'mcp_ui_response') {
    if (typeof message.req_id !== 'string' || message.req_id.trim().length === 0) {
      throw new Error('mcp_ui_response bắt buộc có req_id không rỗng');
    }
    if (typeof message.ok !== 'boolean') {
      throw new Error('mcp_ui_response bắt buộc có trường ok kiểu boolean');
    }
  }
}

export class WebSocketCupTransport implements CupTransport {
  private readonly url: string;
  private readonly token: string;
  private readonly wsFactory: (url: string, protocols: string[]) => WebSocket;
  private ws: WebSocket | null = null;
  private _state: CupConnectionState = 'disconnected';
  private readonly envelopeHandlers = new Set<(envelope: BodyLinkEnvelope) => void>();
  private readonly controlHandlers = new Set<(message: CupControlInbound) => void>();
  private readonly stateHandlers = new Set<(state: CupConnectionState) => void>();
  private readonly errorHandlers = new Set<(error: Error) => void>();

  constructor(options: WebSocketCupTransportOptions = {}) {
    const baseUrl = options.url ?? DEFAULT_CUP_BRIDGE_WS_URL;
    const parsed = validateLoopbackWsUrl(baseUrl);
    this.token = (options.token ?? '').trim();
    this.url = parsed.toString();
    this.wsFactory =
      options.webSocketFactory ??
      ((targetUrl: string, protocols: string[]) => new WebSocket(targetUrl, protocols));
  }

  get state(): CupConnectionState {
    return this._state;
  }

  private setState(next: CupConnectionState): void {
    if (this._state === next) return;
    this._state = next;
    for (const handler of this.stateHandlers) {
      handler(next);
    }
  }

  private emitError(err: Error): void {
    for (const handler of this.errorHandlers) {
      handler(err);
    }
  }

  connect(): Promise<void> {
    if (this._state === 'connected') {
      return Promise.resolve();
    }
    this.disconnect();

    let protocols: [string, string];
    try {
      protocols = buildCupWebSocketProtocols(this.token);
    } catch (err) {
      const error = err instanceof Error ? err : new Error(String(err));
      this.emitError(error);
      return Promise.reject(error);
    }

    this.setState('connecting');

    return new Promise<void>((resolve, reject) => {
      let settled = false;
      const ws = this.wsFactory(this.url, protocols);
      ws.binaryType = 'arraybuffer';
      this.ws = ws;

      ws.onopen = () => {
        if (this.ws !== ws) return;
        if (typeof ws.protocol === 'string' && ws.protocol.startsWith(CUP_WS_TOKEN_SUBPROTOCOL_PREFIX)) {
          const err = new Error('Server phản hồi lại subprotocol chứa token phiên');
          this.ws = null;
          this.setState('disconnected');
          this.emitError(err);
          if (!settled) {
            settled = true;
            reject(err);
          }
          try {
            ws.close();
          } catch {
            // Bỏ qua lỗi khi đóng socket không an toàn
          }
          return;
        }
        this.setState('connected');
        if (!settled) {
          settled = true;
          resolve();
        }
      };

      ws.onmessage = (event: MessageEvent) => {
        if (this.ws !== ws) return;
        const payload = event.data;
        if (typeof payload === 'string') {
          try {
            const parsed: unknown = JSON.parse(payload);
            if (isCupControlInbound(parsed)) {
              for (const handler of this.controlHandlers) {
                handler(parsed);
              }
            } else {
              this.emitError(new Error('Tin control JSON không đúng schema QD-CUP-CLIENT'));
            }
          } catch (err) {
            this.emitError(err instanceof Error ? err : new Error(String(err)));
          }
          return;
        }

        if (payload instanceof ArrayBuffer || payload instanceof Uint8Array) {
          try {
            const envelope = decodeEnvelope(payload);
            for (const handler of this.envelopeHandlers) {
              handler(envelope);
            }
          } catch (err) {
            this.emitError(err instanceof Error ? err : new Error(String(err)));
          }
        }
      };

      ws.onerror = () => {
        const err = new Error('Lỗi kết nối WebSocket tới liva-cup-bridge');
        this.emitError(err);
        if (!settled) {
          settled = true;
          reject(err);
        }
      };

      ws.onclose = () => {
        if (this.ws !== ws) return;
        this.ws = null;
        this.setState('disconnected');
        if (!settled) {
          settled = true;
          reject(new Error('Kết nối WebSocket đã đóng trước khi hoàn tất mở'));
        }
      };
    });
  }

  disconnect(): void {
    const active = this.ws;
    this.ws = null;
    if (active) {
      active.onopen = null;
      active.onmessage = null;
      active.onerror = null;
      active.onclose = null;
      try {
        active.close();
      } catch {
        // Bỏ qua lỗi khi socket đã đóng
      }
    }
    this.setState('disconnected');
  }

  sendFrame(seqId: number, message: BodyLinkMessage): void {
    if (!this.ws || this._state !== 'connected') {
      throw new Error('CupTransport chưa ở trạng thái connected');
    }
    assertWebOutboundFrameAllowed(message);
    const bytes = encodeEnvelope(seqId, message);
    this.ws.send(bytes);
  }

  sendControl(message: CupControlOutbound): void {
    if (!this.ws || this._state !== 'connected') {
      throw new Error('CupTransport chưa ở trạng thái connected');
    }
    assertCupControlOutboundValid(message);
    this.ws.send(JSON.stringify(message));
  }

  onEnvelope(handler: (envelope: BodyLinkEnvelope) => void): Unsubscribe {
    this.envelopeHandlers.add(handler);
    return () => this.envelopeHandlers.delete(handler);
  }

  onControl(handler: (message: CupControlInbound) => void): Unsubscribe {
    this.controlHandlers.add(handler);
    return () => this.controlHandlers.delete(handler);
  }

  onStateChange(handler: (state: CupConnectionState) => void): Unsubscribe {
    this.stateHandlers.add(handler);
    return () => this.stateHandlers.delete(handler);
  }

  onError(handler: (error: Error) => void): Unsubscribe {
    this.errorHandlers.add(handler);
    return () => this.errorHandlers.delete(handler);
  }
}

export interface RecordedCupFrame {
  seq_id: number;
  message: BodyLinkMessage;
  bytes: Uint8Array;
}

/** Bản giả in-memory của `CupTransport` để test đơn vị và chạy xem trước cục bộ. */
export class MockCupTransport implements CupTransport {
  private _state: CupConnectionState = 'disconnected';
  readonly sentFrames: RecordedCupFrame[] = [];
  readonly sentControls: CupControlOutbound[] = [];
  private readonly envelopeHandlers = new Set<(envelope: BodyLinkEnvelope) => void>();
  private readonly controlHandlers = new Set<(message: CupControlInbound) => void>();
  private readonly stateHandlers = new Set<(state: CupConnectionState) => void>();
  private readonly errorHandlers = new Set<(error: Error) => void>();

  get state(): CupConnectionState {
    return this._state;
  }

  private setState(next: CupConnectionState): void {
    if (this._state === next) return;
    this._state = next;
    for (const handler of this.stateHandlers) {
      handler(next);
    }
  }

  async connect(): Promise<void> {
    this.setState('connected');
  }

  disconnect(): void {
    this.setState('disconnected');
  }

  sendFrame(seqId: number, message: BodyLinkMessage): void {
    if (this._state !== 'connected') {
      throw new Error('MockCupTransport chưa connected');
    }
    assertWebOutboundFrameAllowed(message);
    const bytes = encodeEnvelope(seqId, message);
    this.sentFrames.push({ seq_id: seqId, message, bytes });
  }

  sendControl(message: CupControlOutbound): void {
    if (this._state !== 'connected') {
      throw new Error('MockCupTransport chưa connected');
    }
    assertCupControlOutboundValid(message);
    this.sentControls.push(message);
  }

  emitBinary(bytes: Uint8Array | ArrayBuffer): void {
    try {
      const envelope = decodeEnvelope(bytes);
      for (const handler of this.envelopeHandlers) {
        handler(envelope);
      }
    } catch (err) {
      this.emitError(err instanceof Error ? err : new Error(String(err)));
    }
  }

  emitEnvelope(seqId: number, message: BodyLinkMessage): void {
    const encoded = encodeEnvelope(seqId, message);
    this.emitBinary(encoded);
  }

  emitControl(message: CupControlInbound): void {
    for (const handler of this.controlHandlers) {
      handler(message);
    }
  }

  emitError(error: Error): void {
    for (const handler of this.errorHandlers) {
      handler(error);
    }
  }

  onEnvelope(handler: (envelope: BodyLinkEnvelope) => void): Unsubscribe {
    this.envelopeHandlers.add(handler);
    return () => this.envelopeHandlers.delete(handler);
  }

  onControl(handler: (message: CupControlInbound) => void): Unsubscribe {
    this.controlHandlers.add(handler);
    return () => this.controlHandlers.delete(handler);
  }

  onStateChange(handler: (state: CupConnectionState) => void): Unsubscribe {
    this.stateHandlers.add(handler);
    return () => this.stateHandlers.delete(handler);
  }

  onError(handler: (error: Error) => void): Unsubscribe {
    this.errorHandlers.add(handler);
    return () => this.errorHandlers.delete(handler);
  }
}
