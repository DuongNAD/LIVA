import { defineComponent, h, nextTick, ref } from 'vue';
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  BodyLinkCodecError,
  FrameType,
  decodeEnvelope,
  encodeEnvelope,
  type BodyLinkMessage,
} from '../../src/cup/bodyLinkCodec';
import { deriveCupUiState } from '../../src/cup/cupConnectionState';
import { CupPresenceTracker } from '../../src/cup/cupPresence';
import { CupTalkButtonController, HOLD_TO_MUTE_MS } from '../../src/cup/cupTalkButton';
import { MockCupTransport } from '../../src/cup/CupTransport';
import {
  defaultFaceData,
  type FaceTrackingData,
  type UseFaceTrackingReturn,
} from '../../src/composables/useFaceTracking';
import { resetVisemes, setVisemeClock } from '../../src/utils/phonemeLipSync';
import { setAvatarRimState } from '../../src/composables/useAvatarRimState';
import CupApp from '../../src/cup/CupApp.vue';

const mockAnalyser = { fftSize: 256 } as unknown as AnalyserNode;
const mockAudioCtx = { currentTime: 4.2 } as unknown as AudioContext;

const speakerMock = {
  flush: vi.fn(),
  stop: vi.fn(),
  close: vi.fn(),
  enqueueSpeakerPayload: vi.fn().mockResolvedValue(undefined),
  getContext: vi.fn(() => mockAudioCtx),
  getAnalyser: vi.fn(() => mockAnalyser),
};

vi.mock('../../src/composables/useSpeakerPlayback', () => ({
  useSpeakerPlayback: () => speakerMock,
}));

const engineMock = {
  startAudioLipSync: vi.fn(),
  stopAudioLipSync: vi.fn(),
  onBargeIn: vi.fn(),
  setThinking: vi.fn(),
  setExpression: vi.fn(),
  setVisemeTimeline: vi.fn(),
  scheduleChunk: vi.fn(),
  syncClock: vi.fn(),
  flush: vi.fn(),
};

const VRMEngineStub = defineComponent({
  name: 'VRMEngine',
  props: ['modelConfig', 'fullScreen', 'screenPos', 'avatarScale'],
  setup(_, { expose }) {
    expose(engineMock);
    return () => h('div', { 'data-testid': 'cup-vrm-engine' });
  },
});

function encodeWithRawPayload(
  op: number,
  payload: Uint8Array,
  seqId = 1,
  version = 1,
  flags = 0,
): Uint8Array {
  const out = new Uint8Array(12 + payload.byteLength);
  const view = new DataView(out.buffer);
  out[0] = version;
  out[1] = op;
  view.setUint16(2, flags, true);
  view.setUint32(4, seqId >>> 0, true);
  view.setUint32(8, payload.byteLength >>> 0, true);
  out.set(payload, 12);
  return out;
}

function expectCodecError(fn: () => unknown, expectedCode: string): void {
  try {
    fn();
    throw new Error(`Expected BodyLinkCodecError(${expectedCode}) but succeeded`);
  } catch (err) {
    expect(err).toBeInstanceOf(BodyLinkCodecError);
    expect((err as BodyLinkCodecError).code).toBe(expectedCode);
  }
}

describe('K5 — cupPresence.ts hành vi khử rung, reset, dispose và zero-delay', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('hỗ trợ enterDebounceMs/awayDebounceMs = 0, kẹp confidence về [0,1] và bỏ qua confidence NaN', () => {
    const emitted: Array<{ state: string; confidence?: number; timestamp_ms: number }> = [];
    let tick = 1000;
    const tracker = new CupPresenceTracker({
      enterDebounceMs: 0,
      awayDebounceMs: 0,
      now: () => (tick += 10),
      onEmit: (p) => emitted.push(p),
    });

    // Ban đầu chưa phát trạng thái -> mẫu away giữ im
    tracker.feed({ isDetected: false });
    expect(emitted).toHaveLength(0);
    expect(tracker.getEmittedState()).toBeNull();
    expect(tracker.getPendingState()).toBeNull();

    // Confidence > 1 bị kẹp về 1 và phát ngay lập tức
    tracker.feed({ isDetected: true, confidence: 1.75 });
    expect(emitted).toHaveLength(1);
    expect(emitted[0]).toEqual({
      state: 'present',
      source: 'vision',
      confidence: 1,
      timestamp_ms: 1010,
    });
    expect(tracker.getEmittedState()).toBe('present');

    // Chuyển sang away ngay lập tức với awayDebounceMs = 0 (không gắn confidence)
    tracker.feed({ isDetected: false });
    expect(emitted).toHaveLength(2);
    expect(emitted[1]).toEqual({
      state: 'away',
      source: 'vision',
      timestamp_ms: 1020,
    });

    // reset() đưa về null và xoá lastConfidence -> confidence NaN không gắn vào payload
    tracker.reset();
    expect(tracker.getEmittedState()).toBeNull();
    tracker.feed({ isDetected: false });
    expect(emitted).toHaveLength(2);

    tracker.feed({ isDetected: true, confidence: Number.NaN });
    expect(emitted).toHaveLength(3);
    expect(emitted[2].confidence).toBeUndefined();
  });

  it('theo dõi getPendingState, huỷ bộ đếm ngược khi trạng thái hồi lại, và dispose ngăn callback bắn', () => {
    const emitted: string[] = [];
    const tracker = new CupPresenceTracker({
      enterDebounceMs: 500,
      awayDebounceMs: 1000,
      onEmit: (p) => emitted.push(p.state),
    });

    tracker.feed({ isDetected: true, confidence: -0.5 });
    expect(tracker.getPendingState()).toBe('present');
    // Feed trùng trạng thái đang chờ giữ nguyên timer
    tracker.feed({ isDetected: true, confidence: 0.4 });
    expect(tracker.getPendingState()).toBe('present');

    vi.advanceTimersByTime(500);
    expect(emitted).toEqual(['present']);
    expect(tracker.getPendingState()).toBeNull();

    // Bắt đầu đếm away nhưng mặt quay lại trước ngưỡng -> huỷ timer away
    tracker.feed({ isDetected: false });
    expect(tracker.getPendingState()).toBe('away');
    vi.advanceTimersByTime(400);
    tracker.feed({ isDetected: true });
    expect(tracker.getPendingState()).toBeNull();
    vi.advanceTimersByTime(2000);
    expect(emitted).toEqual(['present']);

    // dispose() huỷ timer away đang chờ
    tracker.feed({ isDetected: false });
    expect(tracker.getPendingState()).toBe('away');
    tracker.dispose();
    expect(tracker.getPendingState()).toBeNull();
    vi.advanceTimersByTime(2000);
    expect(emitted).toEqual(['present']);
  });
});

describe('K5 — cupTalkButton.ts hành vi giữ-tắt-mic, isPressing và forceIdleIfTalking', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('theo dõi isPressing, bỏ qua pressStart lặp / pressEnd rỗng, và giữ muted khi forceIdleIfTalking', () => {
    const transitions: string[] = [];
    const ctrl = new CupTalkButtonController({
      holdToMuteMs: HOLD_TO_MUTE_MS,
      onModeChange: (m) => transitions.push(m),
    });

    expect(ctrl.isPressing()).toBe(false);
    expect(ctrl.getMode()).toBe('idle');

    // pressEnd khi chưa bấm không làm đổi trạng thái
    ctrl.pressEnd();
    expect(transitions).toEqual([]);

    // pressStart + lặp pressStart không đặt lại timer
    ctrl.pressStart();
    expect(ctrl.isPressing()).toBe(true);
    ctrl.pressStart();
    vi.advanceTimersByTime(HOLD_TO_MUTE_MS);
    expect(ctrl.getMode()).toBe('muted');
    expect(transitions).toEqual(['muted']);

    // Nhả phím sau khi hold đã kích hoạt không chuyển sang talking
    ctrl.pressEnd();
    expect(ctrl.isPressing()).toBe(false);
    expect(ctrl.getMode()).toBe('muted');

    // forceIdleIfTalking phải giữ nguyên muted chủ động
    ctrl.forceIdleIfTalking();
    expect(ctrl.getMode()).toBe('muted');

    // Bấm nhanh khi đang muted sẽ mở mic vào talking
    ctrl.pressStart();
    ctrl.pressEnd();
    expect(ctrl.getMode()).toBe('talking');

    // forceIdleIfTalking chuyển talking -> idle và huỷ press đang giữ
    ctrl.pressStart();
    expect(ctrl.isPressing()).toBe(true);
    ctrl.forceIdleIfTalking();
    expect(ctrl.isPressing()).toBe(false);
    expect(ctrl.getMode()).toBe('idle');

    // Giữ để tắt mic rồi giữ tiếp để mở về idle
    ctrl.pressStart();
    vi.advanceTimersByTime(HOLD_TO_MUTE_MS);
    ctrl.pressEnd();
    expect(ctrl.getMode()).toBe('muted');

    ctrl.pressStart();
    vi.advanceTimersByTime(HOLD_TO_MUTE_MS);
    ctrl.pressEnd();
    expect(ctrl.getMode()).toBe('idle');

    ctrl.dispose();
  });
});

describe('K5 — cupConnectionState.ts các nhánh trạng thái ghép đôi và kết nối', () => {
  it('xử lý disconnected sau unpaired, pairing, connecting đã ghép đôi, và reconnecting có/không attempt', () => {
    const unpairedDisconnected = deriveCupUiState(
      'disconnected',
      { type: 'status', connection: 'unpaired', paired: false },
      true,
      false,
    );
    expect(unpairedDisconnected.connectionState).toBe('unpaired');
    expect(unpairedDisconnected.isSleeping).toBe(true);

    const firstConnectFailed = deriveCupUiState('disconnected', null, false, true);
    expect(firstConnectFailed.connectionState).toBe('reconnecting');
    expect(firstConnectFailed.connectionLabel).toBe('Mất kết nối LIVA');
    expect(firstConnectFailed.isSleeping).toBe(true);

    const pairingState = deriveCupUiState(
      'connected',
      { type: 'status', connection: 'pairing', paired: false },
      true,
    );
    expect(pairingState.connectionState).toBe('unpaired');
    expect(pairingState.connectionLabel).toBe('Đang ghép đôi…');
    expect(pairingState.isSleeping).toBe(false);

    const pairedConnecting = deriveCupUiState(
      'connected',
      { type: 'status', connection: 'connecting', paired: true },
      true,
    );
    expect(pairedConnecting.connectionState).toBe('connecting');
    expect(pairedConnecting.paired).toBe(true);
    expect(pairedConnecting.isSleeping).toBe(false);

    const reconnectingNoAttempt = deriveCupUiState(
      'connected',
      { type: 'status', connection: 'reconnecting', paired: true },
      true,
    );
    expect(reconnectingNoAttempt.reconnectDetail).toBeNull();
    expect(reconnectingNoAttempt.isSleeping).toBe(true);

    const reconnectingAttempt = deriveCupUiState(
      'connected',
      { type: 'status', connection: 'reconnecting', paired: true, attempt: 4 },
      true,
    );
    expect(reconnectingAttempt.reconnectDetail).toBe('Lần thử #4');
  });
});

describe('K5 — bodyLinkCodec.ts từ chối khung và payload sai quy cách', () => {
  const enc = new TextEncoder();

  it('từ chối SPEAKER_OUT, FLUSH, ACK_PLAYING, PING/PONG sai độ dài hoặc trường không hợp lệ', () => {
    // SPEAKER_OUT sample_rate = 0
    const badSpeaker = new Uint8Array(14);
    const spView = new DataView(badSpeaker.buffer);
    spView.setUint32(0, 1, true);
    spView.setUint32(4, 1, true);
    spView.setUint32(8, 0, true); // sample_rate = 0
    expectCodecError(
      () => decodeEnvelope(encodeWithRawPayload(FrameType.SPEAKER_OUT, badSpeaker)),
      'invalid_payload',
    );

    // FLUSH sai độ dài & reason không hợp lệ
    expectCodecError(
      () => decodeEnvelope(encodeWithRawPayload(FrameType.FLUSH, new Uint8Array(4))),
      'invalid_payload_length',
    );
    const badFlushReason = new Uint8Array([1, 0, 0, 0, 99]);
    expectCodecError(
      () => decodeEnvelope(encodeWithRawPayload(FrameType.FLUSH, badFlushReason)),
      'invalid_payload',
    );

    // ACK_PLAYING != 8 bytes & PING != 16 bytes
    expectCodecError(
      () => decodeEnvelope(encodeWithRawPayload(FrameType.ACK_PLAYING, new Uint8Array(6))),
      'invalid_payload_length',
    );
    expectCodecError(
      () => decodeEnvelope(encodeWithRawPayload(FrameType.PING, new Uint8Array(8))),
      'invalid_payload_length',
    );
  });

  it('từ chối HELLO/HELLO_ACK/PAIR_*/PRESENCE có version sai, hex hỏng hoặc confidence ngoài [0,1]', () => {
    const jsonFrame = (op: number, obj: unknown) =>
      encodeWithRawPayload(op, enc.encode(JSON.stringify(obj)));

    expectCodecError(
      () =>
        decodeEnvelope(
          jsonFrame(FrameType.HELLO, {
            protocol_major: 99,
            protocol_minor: 0,
            device_id: 'cup-1',
          }),
        ),
      'unsupported_version',
    );

    expectCodecError(
      () =>
        decodeEnvelope(
          jsonFrame(FrameType.HELLO_ACK, {
            protocol_major: 2,
            protocol_minor: 0,
            server_id: 'srv',
            heartbeat_interval_ms: 5000,
            max_payload_bytes: 65536,
          }),
        ),
      'unsupported_version',
    );

    expectCodecError(
      () =>
        decodeEnvelope(
          jsonFrame(FrameType.HELLO_ACK, {
            protocol_major: 1,
            protocol_minor: 0,
            server_id: 'srv',
            heartbeat_interval_ms: 0,
            max_payload_bytes: 65536,
          }),
        ),
      'invalid_payload',
    );

    expectCodecError(
      () =>
        decodeEnvelope(
          jsonFrame(FrameType.PAIR_START, {
            protocol_major: 2,
            device_id: 'cup-1',
            device_name: 'cup',
            spake_msg_a: 'aabb',
          }),
        ),
      'unsupported_version',
    );

    expectCodecError(
      () =>
        decodeEnvelope(
          jsonFrame(FrameType.PAIR_START, {
            protocol_major: 1,
            device_id: 'cup-1',
            device_name: 'cup',
            spake_msg_a: 'not-hex!',
          }),
        ),
      'invalid_payload',
    );

    expectCodecError(
      () =>
        decodeEnvelope(
          jsonFrame(FrameType.PAIR_CHALLENGE, {
            spake_msg_b: 'zz',
          }),
        ),
      'invalid_payload',
    );

    expectCodecError(
      () =>
        decodeEnvelope(
          jsonFrame(FrameType.PAIR_CONFIRM, {
            client_confirm: 'abcd', // phải đủ 64 ký tự hex
          }),
        ),
      'invalid_payload',
    );

    expectCodecError(
      () =>
        decodeEnvelope(
          jsonFrame(FrameType.PRESENCE, {
            state: 'present',
            source: 'vision',
            confidence: 1.5,
            timestamp_ms: 100,
          }),
        ),
      'invalid_payload',
    );

    // Header sai version, opcode lạ, và flags != 0
    expectCodecError(
      () => decodeEnvelope(encodeWithRawPayload(FrameType.PING, new Uint8Array(16), 1, 9, 0)),
      'unsupported_version',
    );
    expectCodecError(
      () => decodeEnvelope(encodeWithRawPayload(0xfe, new Uint8Array(0), 1, 1, 0)),
      'unknown_opcode',
    );
    expectCodecError(
      () => decodeEnvelope(encodeWithRawPayload(FrameType.PING, new Uint8Array(16), 1, 1, 1)),
      'non_zero_flags',
    );
  });

  it('encode/decode roundtrip các khung điều khiển PONG, STATE, ERROR, MCP_MESSAGE', () => {
    const msgs: BodyLinkMessage[] = [
      { type: 'pong', data: { nonce: 42, timestamp_ms: 123456 } },
      { type: 'state', data: { state: 'interrupted', turn_epoch: 5 } },
      { type: 'error', data: { code: 'ERR_BUSY', message: 'busy', fatal: false } },
      { type: 'mcp_message', data: { payload: { jsonrpc: '2.0', id: 1, method: 'ping' } } },
    ];
    for (const [idx, msg] of msgs.entries()) {
      const wire = encodeEnvelope(idx + 1, msg);
      const decoded = decodeEnvelope(wire);
      expect(decoded.seq_id).toBe(idx + 1);
      expect(decoded.message).toEqual(msg);
    }
  });
});

describe('K5 — CupApp.vue hành vi bàn phím, cử chỉ bảng thông tin, lỗi kết nối và ngắt lượt', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetVisemes();
    setVisemeClock(null);
    setAvatarRimState('idle');
  });

  it('xử lý phím Space (bỏ qua input & repeat), phím blur, cử chỉ bảng thông tin, state interrupted và lỗi sendFrame', async () => {
    const transport = new MockCupTransport();
    const isTracking = ref(false);
    const faceData = ref<FaceTrackingData>(defaultFaceData());
    const startTracking = vi.fn(async () => {
      isTracking.value = true;
    });
    const stopTracking = vi.fn(() => {
      isTracking.value = false;
    });
    const fakeFaceTracking: UseFaceTrackingReturn = {
      isTracking,
      isInitializing: ref(false),
      error: ref<string | null>(null),
      faceData,
      startTracking,
      stopTracking,
    };

    const wrapper = mount(CupApp, {
      props: { transport, faceTracking: fakeFaceTracking },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await nextTick();
    await nextTick();

    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      device_id: 'cup-k5',
    });
    await nextTick();

    const vm = wrapper.vm as unknown as {
      micMode: string;
      isInfoOpen: boolean;
      bridgeError: { code: string; message: string } | null;
      sendMicSamples: (samples: number[], ts?: number) => boolean;
      togglePresenceCamera: () => Promise<void>;
    };

    // Space từ input bị bỏ qua
    const inputEl = document.createElement('input');
    document.body.appendChild(inputEl);
    const inputEvt = new KeyboardEvent('keydown', { code: 'Space', bubbles: true });
    Object.defineProperty(inputEvt, 'target', { value: inputEl });
    window.dispatchEvent(inputEvt);
    expect(vm.micMode).toBe('idle');
    inputEl.remove();

    // Space keydown (không repeat) -> keyup kích hoạt talking
    window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Space', repeat: true }));
    expect(vm.micMode).toBe('idle');
    window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Space' }));
    window.dispatchEvent(new KeyboardEvent('keyup', { code: 'Space' }));
    await nextTick();
    expect(vm.micMode).toBe('talking');

    // Space keydown rồi blur cửa sổ sẽ huỷ thao tác bấm mà giữ chế độ hiện tại
    window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Space' }));
    window.dispatchEvent(new Event('blur'));
    await nextTick();
    expect(vm.micMode).toBe('talking');

    // Khi sendFrame ném lỗi, sendMicSamples trả false an toàn không văng ngoại lệ
    const origSendFrame = transport.sendFrame.bind(transport);
    vi.spyOn(transport, 'sendFrame').mockImplementationOnce(() => {
      throw new Error('ws_closed');
    });
    expect(vm.sendMicSamples([100, -100], 500)).toBe(false);
    vi.spyOn(transport, 'sendFrame').mockImplementation(origSendFrame);

    // Nhận control error & pairing_result (ok=true và ok=false)
    transport.emitControl({ type: 'error', code: 'ERR_TEST', message: 'lỗi thử nghiệm' });
    await nextTick();
    expect(vm.bridgeError).toEqual({ type: 'error', code: 'ERR_TEST', message: 'lỗi thử nghiệm' });
    transport.emitControl({ type: 'pairing_result', ok: true, device_id: 'cup-k5' });
    transport.emitControl({
      type: 'pairing_result',
      ok: false,
      error_code: 'ERR_PAIR_LOCKED',
      message: 'sai mã',
    });

    // Nhận envelope STATE = interrupted -> flush loa và engine
    transport.emitEnvelope(20, {
      type: 'state',
      data: { state: 'interrupted', turn_epoch: 2 },
    });
    await nextTick();
    expect(speakerMock.flush).toHaveBeenCalled();
    expect(engineMock.flush).toHaveBeenCalled();

    // Nhận FLUSH barge_in -> chặn epoch cũ và gọi onBargeIn
    transport.emitEnvelope(21, {
      type: 'flush',
      data: { min_turn_epoch: 5, reason: 'barge_in' },
    });
    await nextTick();
    expect(engineMock.onBargeIn).toHaveBeenCalled();

    // Khung viseme & speaker_out thuộc epoch cũ (< 5) phải bị epochGate bỏ qua
    engineMock.setVisemeTimeline.mockClear();
    speakerMock.enqueueSpeakerPayload.mockClear();
    transport.emitEnvelope(22, {
      type: 'viseme',
      data: { turn_epoch: 3, base_seq_id: 1, visemes: [{ v: 'aa', t_ms: 0 }] },
    });
    transport.emitEnvelope(23, {
      type: 'speaker_out',
      data: { turn_epoch: 3, chunk_seq: 1, sample_rate: 24000, samples: [100] },
    });
    await nextTick();
    expect(engineMock.setVisemeTimeline).not.toHaveBeenCalled();
    expect(speakerMock.enqueueSpeakerPayload).not.toHaveBeenCalled();

    // Phím tắt KeyI mở & Escape đóng bảng thông tin
    window.dispatchEvent(new KeyboardEvent('keydown', { code: 'KeyI' }));
    await nextTick();
    expect(vm.isInfoOpen).toBe(true);
    window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Escape', key: 'Escape' }));
    await nextTick();
    expect(vm.isInfoOpen).toBe(false);

    // Chạm đúp thanh trạng thái mở bảng thông tin
    const statusBar = wrapper.find('[data-testid="cup-status-bar"]');
    if (statusBar.exists()) {
      await statusBar.trigger('click');
      await statusBar.trigger('click');
      await nextTick();
    }

    // Bật camera hiện diện rồi unmount -> tự gọi stopTracking
    await vm.togglePresenceCamera();
    expect(startTracking).toHaveBeenCalledTimes(1);
    wrapper.unmount();
    expect(stopTracking).toHaveBeenCalledTimes(1);
  });

  it('xử lý connect() thất bại và transport onError an toàn, đưa màn vào trạng thái ngủ', async () => {
    const transport = new MockCupTransport();
    vi.spyOn(transport, 'connect').mockRejectedValueOnce(new Error('bridge_offline'));

    const wrapper = mount(CupApp, {
      props: { transport },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await nextTick();
    await nextTick();

    const vm = wrapper.vm as unknown as {
      isSleeping: boolean;
      uiState: { connectionState: string };
    };
    expect(vm.isSleeping).toBe(true);
    expect(vm.uiState.connectionState).toBe('reconnecting');

    wrapper.unmount();
  });
});
