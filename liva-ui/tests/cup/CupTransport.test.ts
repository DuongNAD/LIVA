import { describe, expect, it, vi } from 'vitest';
import {
  encodeEnvelope,
  type BodyLinkEnvelope,
} from '../../src/cup/bodyLinkCodec';
import {
  DEFAULT_CUP_BRIDGE_WS_URL,
  MockCupTransport,
  validateLoopbackWsUrl,
  WebSocketCupTransport,
  type CupControlInbound,
} from '../../src/cup/CupTransport';

class FakeWebSocket {
  static instances: FakeWebSocket[] = [];
  readonly url: string;
  binaryType = 'blob';
  readonly sent: Array<string | Uint8Array> = [];
  closed = false;
  onopen: ((ev: Event) => void) | null = null;
  onmessage: ((ev: MessageEvent) => void) | null = null;
  onerror: ((ev: Event) => void) | null = null;
  onclose: ((ev: CloseEvent) => void) | null = null;

  constructor(url: string) {
    this.url = url;
    FakeWebSocket.instances.push(this);
  }

  send(data: string | Uint8Array): void {
    this.sent.push(data);
  }

  close(): void {
    this.closed = true;
    this.onclose?.(new Event('close') as unknown as CloseEvent);
  }

  triggerOpen(): void {
    this.onopen?.(new Event('open'));
  }

  triggerMessage(data: unknown): void {
    this.onmessage?.({ data } as MessageEvent);
  }

  triggerError(): void {
    this.onerror?.(new Event('error'));
  }
}

describe('CupTransport.ts', () => {
  it('validateLoopbackWsUrl chỉ cho phép ws/wss trên loopback', () => {
    expect(validateLoopbackWsUrl(DEFAULT_CUP_BRIDGE_WS_URL).hostname).toBe('127.0.0.1');
    expect(validateLoopbackWsUrl('ws://localhost:9444').hostname).toBe('localhost');
    expect(validateLoopbackWsUrl('wss://[::1]:9444').hostname).toBe('[::1]');

    expect(() => validateLoopbackWsUrl('ws://192.168.1.25:9444')).toThrow();
    expect(() => validateLoopbackWsUrl('ws://example.com:9444')).toThrow();
    expect(() => validateLoopbackWsUrl('http://127.0.0.1:9444')).toThrow();
    expect(() => validateLoopbackWsUrl('not a url')).toThrow();
  });

  it('WebSocketCupTransport kết nối 127.0.0.1:9444 kèm token, tách khung binary Body Link và control JSON', async () => {
    FakeWebSocket.instances = [];
    const transport = new WebSocketCupTransport({
      url: DEFAULT_CUP_BRIDGE_WS_URL,
      token: 'tok-abc-123',
      webSocketFactory: (url) => new FakeWebSocket(url) as unknown as WebSocket,
    });

    const receivedEnvelopes: BodyLinkEnvelope[] = [];
    const receivedControls: CupControlInbound[] = [];
    const errors: Error[] = [];
    const states: string[] = [];

    transport.onEnvelope((env) => receivedEnvelopes.push(env));
    transport.onControl((msg) => receivedControls.push(msg));
    transport.onError((err) => errors.push(err));
    transport.onStateChange((st) => states.push(st));

    const connectPromise = transport.connect();
    expect(states).toEqual(['connecting']);
    const ws = FakeWebSocket.instances[0];
    expect(ws.url).toBe('ws://127.0.0.1:9444/?token=tok-abc-123');
    expect(ws.binaryType).toBe('arraybuffer');

    ws.triggerOpen();
    await connectPromise;

    expect(transport.state).toBe('connected');
    expect(states).toEqual(['connecting', 'connected']);
    expect(JSON.parse(ws.sent[0] as string)).toEqual({ type: 'auth', token: 'tok-abc-123' });

    // Khung binary STATE
    const stateFrame = encodeEnvelope(5, {
      type: 'state',
      data: { state: 'listening', turn_epoch: 2 },
    });
    ws.triggerMessage(stateFrame.buffer.slice(0));
    expect(receivedEnvelopes).toHaveLength(1);
    expect(receivedEnvelopes[0].frame_type).toBe('STATE');

    // Khung JSON control
    ws.triggerMessage(JSON.stringify({ type: 'bridge_status', connected_to_core: true }));
    expect(receivedControls).toEqual([{ type: 'bridge_status', connected_to_core: true }]);

    // Lỗi khung binary hỏng
    ws.triggerMessage(new Uint8Array([0x09, 0x01]).buffer);
    expect(errors.length).toBeGreaterThanOrEqual(1);

    // Gửi ACK_PLAYING và control outbound
    transport.sendFrame(7, {
      type: 'ack_playing',
      data: { turn_epoch: 2, played_seq_id: 4 },
    });
    transport.sendControl({ type: 'ping_bridge' });
    expect(ws.sent).toHaveLength(3);
    expect(ws.sent[1]).toBeInstanceOf(Uint8Array);
    expect(JSON.parse(ws.sent[2] as string)).toEqual({ type: 'ping_bridge' });

    transport.disconnect();
    expect(ws.closed).toBe(true);
    expect(transport.state).toBe('disconnected');
    expect(() =>
      transport.sendControl({ type: 'ping_bridge' })
    ).toThrow();
  });

  it('WebSocketCupTransport từ chối Promise khi socket lỗi trước khi mở', async () => {
    FakeWebSocket.instances = [];
    const errorSpy = vi.fn();
    const transport = new WebSocketCupTransport({
      webSocketFactory: (url) => new FakeWebSocket(url) as unknown as WebSocket,
    });
    transport.onError(errorSpy);

    const p = transport.connect();
    FakeWebSocket.instances[0].triggerError();
    await expect(p).rejects.toThrow();
    expect(errorSpy).toHaveBeenCalledTimes(1);
  });

  it('MockCupTransport hoạt động đồng bộ cho unit test và preview', async () => {
    const mock = new MockCupTransport();
    const seen: BodyLinkEnvelope[] = [];
    const controls: CupControlInbound[] = [];
    const unsubEnv = mock.onEnvelope((e) => seen.push(e));
    mock.onControl((c) => controls.push(c));

    expect(() =>
      mock.sendFrame(1, { type: 'flush', data: { min_turn_epoch: 1, reason: 'user_stop' } })
    ).toThrow();

    await mock.connect();
    expect(mock.state).toBe('connected');

    mock.emitEnvelope(1, {
      type: 'state',
      data: { state: 'thinking', turn_epoch: 3 },
    });
    expect(seen).toHaveLength(1);
    expect(seen[0].message.type).toBe('state');

    unsubEnv();
    mock.emitEnvelope(2, { type: 'state', data: { state: 'idle', turn_epoch: 3 } });
    expect(seen).toHaveLength(1);

    mock.emitControl({ type: 'pairing_state', paired: true });
    expect(controls).toEqual([{ type: 'pairing_state', paired: true }]);

    mock.sendFrame(10, { type: 'ack_playing', data: { turn_epoch: 3, played_seq_id: 9 } });
    mock.sendControl({ type: 'hello_ui' });
    expect(mock.sentFrames).toHaveLength(1);
    expect(mock.sentFrames[0].seq_id).toBe(10);
    expect(mock.sentControls).toEqual([{ type: 'hello_ui' }]);

    mock.disconnect();
    expect(mock.state).toBe('disconnected');
  });
});
