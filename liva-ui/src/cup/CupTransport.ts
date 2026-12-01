/**
 * CupTransport.ts — Giao tiếp WebSocket loopback tới `liva-cup-bridge` + bản giả test
 * ====================================================================================
 * Theo QD-CUP-CLIENT:
 * - Bản thật chỉ kết nối `ws://127.0.0.1:<port>` (mặc định 9444) kèm token phiên.
 * - Khung binary chuyển nguyên vẹn chuẩn Body Link v1 (`bodyLinkCodec.ts`).
 * - Khung text JSON dùng cho kênh điều khiển nhỏ giữa bridge và trang web.
 */

import {
  decodeEnvelope,
  encodeEnvelope,
  type BodyLinkEnvelope,
  type BodyLinkMessage,
} from './bodyLinkCodec';

export const DEFAULT_CUP_BRIDGE_WS_URL = 'ws://127.0.0.1:9444';

export type CupConnectionState = 'disconnected' | 'connecting' | 'connected';

export interface CupControlInbound {
  type: string;
  [key: string]: unknown;
}

export interface CupControlOutbound {
  type: string;
  [key: string]: unknown;
}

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
  /** URL WebSocket cầu nối cục bộ (mặc định `ws://127.0.0.1:9444`). */
  url?: string;
  /** Token phiên ngẫu nhiên do `liva-cup-bridge` cấp cho trang web cục bộ. */
  token?: string;
  /** Tiêm constructor WebSocket khi chạy unit test ngoài trình duyệt. */
  webSocketFactory?: (url: string) => WebSocket;
}

const LOOPBACK_HOSTS = new Set(['127.0.0.1', 'localhost', '::1', '[::1]']);

/** Chỉ cho phép kết nối `ws:`/`wss:` trên địa chỉ loopback theo ranh giới QD-CUP-CLIENT. */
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
  return parsed;
}

export class WebSocketCupTransport implements CupTransport {
  private readonly url: string;
  private readonly token: string;
  private readonly wsFactory: (url: string) => WebSocket;
  private ws: WebSocket | null = null;
  private _state: CupConnectionState = 'disconnected';
  private readonly envelopeHandlers = new Set<(envelope: BodyLinkEnvelope) => void>();
  private readonly controlHandlers = new Set<(message: CupControlInbound) => void>();
  private readonly stateHandlers = new Set<(state: CupConnectionState) => void>();
  private readonly errorHandlers = new Set<(error: Error) => void>();

  constructor(options: WebSocketCupTransportOptions = {}) {
    const baseUrl = options.url ?? DEFAULT_CUP_BRIDGE_WS_URL;
    const parsed = validateLoopbackWsUrl(baseUrl);
    this.token = options.token ?? '';
    if (this.token.length > 0 && !parsed.searchParams.has('token')) {
      parsed.searchParams.set('token', this.token);
    }
    this.url = parsed.toString();
    this.wsFactory =
      options.webSocketFactory ?? ((targetUrl: string) => new WebSocket(targetUrl));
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
    this.setState('connecting');

    return new Promise<void>((resolve, reject) => {
      let settled = false;
      const ws = this.wsFactory(this.url);
      ws.binaryType = 'arraybuffer';
      this.ws = ws;

      ws.onopen = () => {
        if (this.ws !== ws) return;
        this.setState('connected');
        if (this.token.length > 0) {
          ws.send(JSON.stringify({ type: 'auth', token: this.token }));
        }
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
            const parsed = JSON.parse(payload) as CupControlInbound;
            if (parsed && typeof parsed === 'object' && typeof parsed.type === 'string') {
              for (const handler of this.controlHandlers) {
                handler(parsed);
              }
            } else {
              this.emitError(new Error('Tin control JSON thiếu trường type'));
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
    const bytes = encodeEnvelope(seqId, message);
    this.ws.send(bytes);
  }

  sendControl(message: CupControlOutbound): void {
    if (!this.ws || this._state !== 'connected') {
      throw new Error('CupTransport chưa ở trạng thái connected');
    }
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
    const bytes = encodeEnvelope(seqId, message);
    this.sentFrames.push({ seq_id: seqId, message, bytes });
  }

  sendControl(message: CupControlOutbound): void {
    if (this._state !== 'connected') {
      throw new Error('MockCupTransport chưa connected');
    }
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
