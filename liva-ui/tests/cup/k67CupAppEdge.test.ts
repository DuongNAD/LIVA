/**
 * k67CupAppEdge.test.ts — K67 (TEST-UI-CUP-SETUPJS)
 * =================================================
 * Phủ các nhánh mất kết nối, nối lại, hết thời gian, ghép đôi lại, chế độ demo/preview,
 * và xử lý lỗi truyền tin của `liva-ui/src/cup/CupApp.vue` (không sửa mã nguồn).
 */
import { defineComponent, h, nextTick, ref } from 'vue';
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  defaultFaceData,
  type FaceTrackingData,
  type UseFaceTrackingReturn,
} from '../../src/composables/useFaceTracking';
import { setAvatarRimState } from '../../src/composables/useAvatarRimState';
import { resetVisemes, setVisemeClock } from '../../src/utils/phonemeLipSync';
import { MockCupTransport, type CupControlInbound } from '../../src/cup/CupTransport';
import { PRESENCE_ENTER_DEBOUNCE_MS } from '../../src/cup/cupPresence';
import type { BodyLinkEnvelope } from '../../src/cup/bodyLinkCodec';

const speakerMock = {
  flush: vi.fn(),
  stop: vi.fn(),
  close: vi.fn(),
  enqueueSpeakerPayload: vi.fn().mockResolvedValue(undefined),
  getContext: vi.fn<() => AudioContext | null>(() => null),
  getAnalyser: vi.fn<() => AnalyserNode | null>(() => null),
  __options: null as {
    onChunkScheduled?: (info: { startTimeSec: number; durationSec: number }) => void;
    onPlaybackStarted?: () => void;
    onQueueDrained?: () => void;
  } | null,
};

vi.mock('../../src/composables/useSpeakerPlayback', () => ({
  useSpeakerPlayback: (options?: typeof speakerMock.__options) => {
    speakerMock.__options = options ?? null;
    return speakerMock;
  },
}));

const micCaptureMock = {
  start: vi.fn().mockResolvedValue(undefined),
  stop: vi.fn(),
  __options: null as {
    onSamples?: (samples: number[], timestampMs: number) => void;
    onError?: (err: unknown) => void;
  } | null,
};

vi.mock('../../src/cup/cupMicCapture', () => ({
  createCupMicCapture: (options?: typeof micCaptureMock.__options) => {
    micCaptureMock.__options = options ?? null;
    return micCaptureMock;
  },
}));

const loggerWarnMock = vi.fn();
const loggerInfoMock = vi.fn();
vi.mock('../../src/utils/logger', () => ({
  logger: {
    info: (...args: unknown[]) => loggerInfoMock(...args),
    warn: (...args: unknown[]) => loggerWarnMock(...args),
    error: vi.fn(),
    debug: vi.fn(),
  },
}));

import CupApp from '../../src/cup/CupApp.vue';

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
  props: ['modelConfig', 'fullScreen', 'screenPos', 'avatarScale', 'renderProfile'],
  setup(_, { expose }) {
    expose(engineMock);
    return () => h('div', { 'data-testid': 'cup-vrm-engine' });
  },
});

function makeMockFaceTracking(initiallyTracking = false) {
  const isTracking = ref(initiallyTracking);
  const faceData = ref<FaceTrackingData>({ ...defaultFaceData });
  const startTracking = vi.fn(async () => {
    isTracking.value = true;
  });
  const stopTracking = vi.fn(() => {
    isTracking.value = false;
  });
  const api = {
    isTracking,
    faceData,
    error: ref<string | null>(null),
    startTracking,
    stopTracking,
  } as unknown as UseFaceTrackingReturn;
  return { api, isTracking, faceData, startTracking, stopTracking };
}

describe('K67 — CupApp.vue mất kết nối, nối lại, hết hạn, ghép đôi lại & nhánh lỗi', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    speakerMock.getContext.mockReturnValue(null);
    speakerMock.getAnalyser.mockReturnValue(null);
    resetVisemes();
    setVisemeClock(null);
    setAvatarRimState('idle');
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('xử lý mất kết nối -> ngủ -> nối lại -> tỉnh, transport error, lỗi kết nối non-Error và race unmount', async () => {
    // 1. Kết nối thành công -> emitError -> mất kết nối -> ngủ -> nối lại -> tỉnh
    const transport = new MockCupTransport();
    const ft = makeMockFaceTracking();
    const wrapper = mount(CupApp, {
      props: { transport, faceTracking: ft.api, cameraToolEnabled: false, shutterClosed: true },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await flushPromises();

    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();
    expect(wrapper.get('[data-testid="cup-frame"]').attributes('data-sleeping')).toBe('false');

    // Transport phát lỗi -> phủ activeTransport.onError
    transport.emitError(new Error('socket reset'));
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('socket reset'));

    // Mất kết nối -> nhân vật ngủ; nối lại -> nhân vật tự tỉnh
    transport.emitControl({
      type: 'status',
      connection: 'reconnecting',
      paired: true,
      attempt: 2,
      backoff_ms: 2000,
    });
    await nextTick();
    expect(wrapper.get('[data-testid="cup-frame"]').attributes('data-sleeping')).toBe('true');
    expect(engineMock.setExpression).toHaveBeenCalledWith('relaxed');

    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();
    expect(wrapper.get('[data-testid="cup-frame"]').attributes('data-sleeping')).toBe('false');
    expect(engineMock.setExpression).toHaveBeenCalledWith('neutral');

    // pairing_result thành công/thất bại thiếu trường tuỳ chọn + control/envelope không xác định (default arms)
    transport.emitControl({ type: 'pairing_result', ok: true });
    transport.emitControl({ type: 'pairing_result', ok: false });
    transport.emitControl({ type: 'unknown_ctrl' } as unknown as CupControlInbound);
    expect(loggerInfoMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('(cup)'));
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('(unknown)'));

    const vm = wrapper.vm as unknown as {
      handleEnvelope: (env: BodyLinkEnvelope) => void;
    };
    vm.handleEnvelope({
      header: { version: 1, frameType: 0x05, seqId: 10 },
      message: { type: 'ping', data: { nonce: 1 } } as unknown as BodyLinkEnvelope['message'],
    });
    wrapper.unmount();

    // 2. connect() reject với chuỗi (non-Error) khi còn mounted -> connectFailed=true & isSleeping=true
    const failTransport = new MockCupTransport();
    vi.spyOn(failTransport, 'connect').mockRejectedValueOnce('timeout 5000ms');
    const wFail = mount(CupApp, {
      props: { transport: failTransport, faceTracking: makeMockFaceTracking().api },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await flushPromises();
    expect(wFail.get('[data-testid="cup-frame"]').attributes('data-sleeping')).toBe('true');
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('timeout 5000ms'));
    wFail.unmount();

    // 3. connect() reject SAU KHI unmount -> nhánh isMounted === false trong catch
    let rejectLate!: (e: unknown) => void;
    const lateFailTransport = new MockCupTransport();
    vi.spyOn(lateFailTransport, 'connect').mockImplementationOnce(
      () =>
        new Promise<void>((_, rej) => {
          rejectLate = rej;
        }),
    );
    const wLateFail = mount(CupApp, {
      props: { transport: lateFailTransport, faceTracking: makeMockFaceTracking().api },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    wLateFail.unmount();
    rejectLate(new Error('closed after unmount'));
    await flushPromises();

    // 4. connect() resolve SAU KHI unmount -> nhánh !isMounted trong then
    let resolveLate!: () => void;
    const lateOkTransport = new MockCupTransport();
    vi.spyOn(lateOkTransport, 'connect').mockImplementationOnce(
      () =>
        new Promise<void>((res) => {
          resolveLate = res;
        }),
    );
    const wLateOk = mount(CupApp, {
      props: { transport: lateOkTransport, faceTracking: makeMockFaceTracking().api },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    wLateOk.unmount();
    resolveLate();
    await flushPromises();
    expect(lateOkTransport.sentControls).toHaveLength(0);
  });

  it('phủ các nhánh ?mock=1 (connected, reconnecting+cameraNotice, unpaired, demoState lạ) và wss:// + ?ws=', async () => {
    const origLocation = window.location;
    const mockWsFactory = vi.fn();
    const fakeWs = {
      readyState: 1,
      send: vi.fn(),
      close: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    } as unknown as WebSocket;

    try {
      // 1. ?mock=1 mặc định (không có demoState -> connected, paired=true)
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: new URL('http://127.0.0.1:4173/cup.html?mock=1'),
      });
      const wDefault = mount(CupApp, {
        props: { faceTracking: makeMockFaceTracking().api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });
      await flushPromises();
      expect(wDefault.get('[data-testid="cup-status-bar"]').attributes('data-ui-state')).toBe('connected');
      wDefault.unmount();

      // 2. ?mock=1&demoState=reconnecting&demoCameraNotice=1 -> ngủ, có attempt=3 & hiện thông báo camera
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: new URL('http://127.0.0.1:4173/cup.html?mock=1&demoState=reconnecting&demoCameraNotice=1'),
      });
      const wReconn = mount(CupApp, {
        props: { faceTracking: makeMockFaceTracking().api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });
      await flushPromises();
      await nextTick();
      expect(wReconn.get('[data-testid="cup-status-bar"]').attributes('data-ui-state')).toBe('reconnecting');
      expect(wReconn.get('[data-testid="cup-connection-pill"]').text()).toContain('Lần thử #3');
      expect(wReconn.find('[data-testid="cup-camera-notice"]').exists()).toBe(true);
      wReconn.unmount();

      // 3. ?mock=1&demoState=unpaired -> chưa ghép đôi (paired=false, server_host=null)
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: new URL('http://127.0.0.1:4173/cup.html?mock=1&demoState=unpaired'),
      });
      const wUnpaired = mount(CupApp, {
        props: { faceTracking: makeMockFaceTracking().api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });
      await flushPromises();
      expect(wUnpaired.get('[data-testid="cup-status-bar"]').attributes('data-ui-state')).toBe('unpaired');
      expect(wUnpaired.get('[data-testid="cup-status-bar"]').attributes('data-paired')).toBe('false');
      wUnpaired.unmount();

      // 4. ?mock=1&demoState=bogus -> rơi về mặc định 'connected'
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: new URL('http://127.0.0.1:4173/cup.html?mock=1&demoState=bogus'),
      });
      const wFallback = mount(CupApp, {
        props: { faceTracking: makeMockFaceTracking().api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });
      await flushPromises();
      expect(wFallback.get('[data-testid="cup-status-bar"]').attributes('data-ui-state')).toBe('connected');
      wFallback.unmount();

      // 5. HTTPS loopback với token + tham số ?ws= trong DEV -> nâng wss:// rồi áp dụng ?ws=
      const meta = document.createElement('meta');
      meta.setAttribute('name', 'liva-cup-token');
      meta.setAttribute('content', 'tok1234567890');
      document.head.appendChild(meta);
      vi.stubGlobal(
        'WebSocket',
        vi.fn(function (url: string, protocols: string[]) {
          mockWsFactory(url, protocols);
          return fakeWs;
        }),
      );

      Object.defineProperty(window, 'location', {
        configurable: true,
        value: new URL('https://127.0.0.1:41999/cup.html'),
      });
      const wWss = mount(CupApp, {
        props: { faceTracking: makeMockFaceTracking().api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });
      expect(mockWsFactory).toHaveBeenCalledWith('wss://127.0.0.1:41999/ws', [
        'liva-cup-v1',
        'liva-token.tok1234567890',
      ]);
      wWss.unmount();

      Object.defineProperty(window, 'location', {
        configurable: true,
        value: new URL('http://127.0.0.1:5173/cup.html?ws=ws://127.0.0.1:9448/ws'),
      });
      const wWsOverride = mount(CupApp, {
        props: { faceTracking: makeMockFaceTracking().api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });
      expect(mockWsFactory).toHaveBeenLastCalledWith('ws://127.0.0.1:9448/ws', [
        'liva-cup-v1',
        'liva-token.tok1234567890',
      ]);
      wWsOverride.unmount();
      meta.remove();
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: origLocation,
      });
      vi.unstubAllGlobals();
    }
  });

  it('phủ nhánh lỗi ACK_PLAYING, tràn hàng chờ 256 chunk, playback null ctx/analyser, FLUSH không barge_in, MIC_IN & PRESENCE lỗi', async () => {
    vi.useFakeTimers();
    const transport = new MockCupTransport();
    const ft = makeMockFaceTracking();
    const wrapper = mount(CupApp, {
      props: { transport, faceTracking: ft.api, awayDimStartMs: 100, awayDeepDimMs: 200 },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await flushPromises();
    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();

    // 1. onPlaybackStarted khi ctx === null và analyser === null
    speakerMock.__options?.onPlaybackStarted?.();
    expect(engineMock.syncClock).not.toHaveBeenCalled();
    expect(engineMock.startAudioLipSync).not.toHaveBeenCalled();

    // 2. Xếp > 256 gói SPEAKER_OUT để phủ nhánh cắt trần MAX_PENDING_SPEAKER_ACKS
    for (let i = 0; i < 258; i += 1) {
      transport.emitEnvelope(i + 1, {
        type: 'speaker_out',
        data: { turn_epoch: 1, chunk_seq: i, sample_rate: 24000, samples: [100] },
      });
    }

    // 3. sendFrame ném Error và non-Error khi phát ACK_PLAYING -> bắt lỗi & ghi warn
    const sendSpy = vi.spyOn(transport, 'sendFrame');
    sendSpy.mockImplementationOnce(() => {
      throw new Error('ack send err');
    });
    speakerMock.__options?.onChunkScheduled?.({ startTimeSec: 0.5, durationSec: 0.05 });
    sendSpy.mockImplementationOnce(() => {
      throw 'ack string err';
    });
    speakerMock.__options?.onChunkScheduled?.({ startTimeSec: 0.6, durationSec: 0.05 });
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('ack send err'));
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('ack string err'));

    // 4. FLUSH với reason khác 'barge_in' -> không gọi engine.onBargeIn
    transport.emitEnvelope(999, {
      type: 'flush',
      data: { min_turn_epoch: 2, reason: 'user_stop' },
    });
    expect(engineMock.onBargeIn).not.toHaveBeenCalled();

    // 5. micCapture callbacks: onSamples & onError (Error và string)
    const vm = wrapper.vm as unknown as {
      sendMicSamples: (samples: number[], ts?: number) => boolean;
      togglePresenceCamera: () => Promise<void>;
      wakeScreen: () => void;
      toggleInfoPanel: () => void;
      isInfoOpen: boolean;
    };
    const talkBtn = wrapper.get('[data-testid="cup-talk-button"]');
    await talkBtn.trigger('pointerdown');
    await talkBtn.trigger('pointerup');
    await nextTick();

    // Gọi sendMicSamples với tham số timestampMs mặc định & khi sendFrame ném string error
    expect(vm.sendMicSamples([10, -10])).toBe(true);
    micCaptureMock.__options?.onSamples?.([20, -20], 1234);
    sendSpy.mockImplementationOnce(() => {
      throw 'mic string fail';
    });
    expect(vm.sendMicSamples([30], 1235)).toBe(false);
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('mic string fail'));

    micCaptureMock.__options?.onError?.(new Error('mic hw err'));
    micCaptureMock.__options?.onError?.('mic raw err');
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('mic hw err'));
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('mic raw err'));

    // Khi sleeping / reconnecting -> sendMicSamples trả false (nhánh L400)
    transport.emitControl({ type: 'status', connection: 'reconnecting', paired: true });
    await nextTick();
    expect(vm.sendMicSamples([1, 2], 1236)).toBe(false);

    // Khi uiState chưa chuyển nhưng transport đã disconnect -> nhánh L401
    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();
    // Mở lại talking rồi ngắt transport
    await talkBtn.trigger('pointerdown');
    await talkBtn.trigger('pointerup');
    await nextTick();
    const stateSpy = vi.spyOn(transport, 'state', 'get').mockReturnValue('disconnected');
    expect(vm.sendMicSamples([1, 2], 1237)).toBe(false);
    stateSpy.mockRestore();

    // 6. PRESENCE: khi đang tắt tracking -> đổi faceData bị bỏ qua (nhánh !tracking)
    ft.faceData.value = { ...defaultFaceData, isDetected: true, confidence: 0.9 };
    await nextTick();

    // Bật camera presence -> gặp lỗi sendFrame (Error & string) -> tắt camera bằng togglePresenceCamera
    await vm.togglePresenceCamera();
    expect(ft.startTracking).toHaveBeenCalledTimes(1);

    sendSpy.mockImplementationOnce(() => {
      throw new Error('presence err');
    });
    ft.faceData.value = { ...defaultFaceData, isDetected: true, confidence: 0.95 };
    await nextTick();
    vi.advanceTimersByTime(PRESENCE_ENTER_DEBOUNCE_MS + 50);
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('presence err'));

    // Chuyển sang away rồi lỗi string khi phát away, và ngắt kết nối khi phát presence
    sendSpy.mockImplementationOnce(() => {
      throw 'presence string err';
    });
    ft.faceData.value = { ...defaultFaceData, isDetected: false, confidence: 0 };
    await nextTick();
    vi.advanceTimersByTime(16_000);
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('presence string err'));

    // Phát hiện mặt khi đang ngắt kết nối (bridgeStatus = reconnecting) -> không gửi frame
    transport.emitControl({ type: 'status', connection: 'reconnecting', paired: true });
    await nextTick();
    ft.faceData.value = { ...defaultFaceData, isDetected: true, confidence: 0.92 };
    await nextTick();
    vi.advanceTimersByTime(PRESENCE_ENTER_DEBOUNCE_MS + 50);

    // Bấm togglePresenceCamera khi đang tracking -> gọi stopTracking
    await vm.togglePresenceCamera();
    expect(ft.stopTracking).toHaveBeenCalledTimes(1);

    // 7. MCP UI request: lỗi sendControl (Error & string) và bỏ qua khi transport disconnected
    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();
    const ctrlSpy = vi.spyOn(transport, 'sendControl');
    ctrlSpy.mockImplementationOnce(() => {
      throw new Error('mcp resp err');
    });
    transport.emitControl({ type: 'mcp_ui_request', req_id: 'r1', action: 'get_ui_status' });
    await flushPromises();
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('mcp resp err'));

    ctrlSpy.mockImplementationOnce(() => {
      throw 'mcp resp str err';
    });
    transport.emitControl({ type: 'mcp_ui_request', req_id: 'r2', action: 'get_ui_status' });
    await flushPromises();
    expect(loggerWarnMock).toHaveBeenCalledWith('[Cup]', expect.stringContaining('mcp resp str err'));

    transport.disconnect();
    await nextTick();
    const callsBeforeDisc = ctrlSpy.mock.calls.length;
    transport.emitControl({ type: 'mcp_ui_request', req_id: 'r3', action: 'get_ui_status' });
    await flushPromises();
    expect(ctrlSpy.mock.calls.length).toBe(callsBeforeDisc);

    // 8. Timer overlay dismiss, wakeScreen, toggleInfoPanel (mở rồi đóng), pointercancel & phím trên phần tử soạn thảo
    transport.emitEnvelope(400, {
      type: 'state',
      data: {
        state: 'idle',
        turn_epoch: 2,
        detail: 'timer_fired:t-1:timer:Pha trà',
      },
    });
    await nextTick();
    const timerBtn = wrapper.find('[data-testid="cup-timer-overlay"]');
    expect(timerBtn.exists()).toBe(true);
    await timerBtn.trigger('click');
    await nextTick();
    expect(wrapper.find('[data-testid="cup-timer-overlay"]').exists()).toBe(false);

    vm.wakeScreen();
    vm.toggleInfoPanel();
    expect(vm.isInfoOpen).toBe(true);
    vm.toggleInfoPanel();
    expect(vm.isInfoOpen).toBe(false);

    const frame = wrapper.get('[data-testid="cup-frame"]');
    vi.spyOn(frame.element, 'getBoundingClientRect').mockReturnValue({
      left: 10,
      top: 20,
      width: 400,
      height: 800,
      right: 410,
      bottom: 820,
      x: 10,
      y: 20,
      toJSON: () => ({}),
    });
    const pd = new Event('pointerdown', { bubbles: true });
    Object.defineProperty(pd, 'clientX', { value: 50 });
    Object.defineProperty(pd, 'clientY', { value: 60 });
    frame.element.dispatchEvent(pd);
    await frame.trigger('pointercancel');

    // keydown/keyup với TEXTAREA, SELECT, contentEditable và phím không phải Space
    for (const tag of ['textarea', 'select', 'div'] as const) {
      const el = document.createElement(tag);
      if (tag === 'div') {
        Object.defineProperty(el, 'isContentEditable', { value: true });
      }
      document.body.appendChild(el);
      const kd = new KeyboardEvent('keydown', { code: 'Space' });
      Object.defineProperty(kd, 'target', { value: el });
      window.dispatchEvent(kd);
      const ku = new KeyboardEvent('keyup', { code: 'Space' });
      Object.defineProperty(ku, 'target', { value: el });
      window.dispatchEvent(ku);
      el.remove();
    }
    window.dispatchEvent(new KeyboardEvent('keyup', { code: 'KeyA' }));

    wrapper.unmount();
  });
});
