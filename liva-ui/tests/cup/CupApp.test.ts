import { defineComponent, h, nextTick, ref, watch } from 'vue';
import { mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { parseSpeakerPayload } from '../../src/utils/speakerFrame';
import { currentVisemeFromClock, resetVisemes, setVisemeClock } from '../../src/utils/phonemeLipSync';
import { defaultFaceData, type FaceTrackingData, type UseFaceTrackingReturn } from '../../src/composables/useFaceTracking';
import {
  avatarRimState,
  getAvatarRimState,
  setAvatarRimState,
  type AvatarRimState,
} from '../../src/composables/useAvatarRimState';
import { MockCupTransport } from '../../src/cup/CupTransport';
import { encodeSpeakerPayloadFromBodyLink } from '../../src/cup/cupAudioBridge';
import { PRESENCE_AWAY_DEBOUNCE_MS, PRESENCE_ENTER_DEBOUNCE_MS } from '../../src/cup/cupPresence';
import { HOLD_TO_MUTE_MS } from '../../src/cup/cupTalkButton';
import CupApp from '../../src/cup/CupApp.vue';

const mockAnalyser = { fftSize: 256 } as unknown as AnalyserNode;
const mockAudioCtx = { currentTime: 10.5 } as unknown as AudioContext;

const speakerMock = {
  flush: vi.fn(),
  stop: vi.fn(),
  close: vi.fn(),
  enqueueSpeakerPayload: vi.fn().mockResolvedValue(undefined),
  getContext: vi.fn(() => mockAudioCtx),
  getAnalyser: vi.fn(() => mockAnalyser),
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

describe('CupApp.vue + cupAudioBridge.ts (D9 phần 1)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetVisemes();
    setVisemeClock(null);
    setAvatarRimState('idle');
  });

  it('encodeSpeakerPayloadFromBodyLink chuyển PCM i16 LE sang payload f32 LE cho useSpeakerPlayback', () => {
    const encoded = encodeSpeakerPayloadFromBodyLink({
      turn_epoch: 7,
      chunk_seq: 3,
      sample_rate: 24000,
      samples: [16384, -32768, 0],
    });
    const parsed = parseSpeakerPayload(encoded);
    expect(parsed).not.toBeNull();
    if (!parsed) return;
    expect(parsed.turnEpoch).toBe(7);
    expect(parsed.sampleRate).toBe(24000);
    expect(parsed.samples[0]).toBeCloseTo(0.5, 5);
    expect(parsed.samples[1]).toBeCloseTo(-1.0, 5);
    expect(parsed.samples[2]).toBe(0);
  });

  it('render nền đen dọc 1080×2400, gửi get_status và hiển thị status, nối VISEME, STATE, SPEAKER_OUT, FLUSH', async () => {
    const transport = new MockCupTransport();
    const observedRimStates: AvatarRimState[] = [];
    const stopRimWatch = watch(
      avatarRimState,
      (next) => observedRimStates.push(next),
      { flush: 'sync' }
    );

    const wrapper = mount(CupApp, {
      props: { transport },
      global: {
        stubs: {
          VRMEngine: VRMEngineStub,
        },
      },
    });

    await Promise.resolve();
    await Promise.resolve();
    expect(transport.state).toBe('connected');
    expect(transport.sentControls).toEqual([{ type: 'get_status' }]);
    expect(wrapper.find('[data-testid="cup-stage"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="cup-frame"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="cup-vrm-engine"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="cup-bridge-status"]').exists()).toBe(false);

    // Kênh control JSON: status từ cầu nối -> cập nhật UI
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      server_host: '192.168.1.50',
      server_port: 9443,
    });
    await nextTick();
    const statusEl = wrapper.find('[data-testid="cup-bridge-status"]');
    expect(statusEl.exists()).toBe(true);
    expect(statusEl.attributes('data-connection')).toBe('connected');
    expect(statusEl.attributes('data-paired')).toBe('true');
    expect(statusEl.text()).toBe('connected');

    transport.emitControl({
      type: 'status',
      connection: 'reconnecting',
      paired: true,
      attempt: 2,
      backoff_ms: 2000,
    });
    await nextTick();
    expect(statusEl.attributes('data-connection')).toBe('reconnecting');
    expect(statusEl.text()).toBe('reconnecting');

    // 1. STATE → trạng thái nghe / nghĩ / nói & viền sáng (useAvatarRimState)
    transport.emitEnvelope(1, { type: 'state', data: { state: 'listening', turn_epoch: 4 } });
    expect(getAvatarRimState()).toBe('listen');
    expect(engineMock.setThinking).toHaveBeenLastCalledWith(false);

    transport.emitEnvelope(2, { type: 'state', data: { state: 'thinking', turn_epoch: 4 } });
    expect(getAvatarRimState()).toBe('think');
    expect(engineMock.setThinking).toHaveBeenLastCalledWith(true);

    transport.emitEnvelope(3, { type: 'state', data: { state: 'speaking', turn_epoch: 4 } });
    expect(getAvatarRimState()).toBe('speak');
    expect(engineMock.setThinking).toHaveBeenLastCalledWith(false);

    // 2. VISEME → nối vào VRMEngine & phonemeLipSync
    transport.emitEnvelope(4, {
      type: 'viseme',
      data: {
        turn_epoch: 4,
        base_seq_id: 0,
        visemes: [
          { v: 'nil', t_ms: 0 },
          { v: 'aa', t_ms: 80 },
          { v: 'oh', t_ms: 200 },
        ],
      },
    });
    expect(engineMock.setVisemeTimeline).toHaveBeenCalledWith(4, [
      { v: 'nil', tMs: 0 },
      { v: 'aa', tMs: 80 },
      { v: 'oh', tMs: 200 },
    ]);

    // 3. SPEAKER_OUT → giải mã PCM i16 → f32 và xếp lịch phát + đồng bộ đồng hồ khẩu hình
    transport.emitEnvelope(5, {
      type: 'speaker_out',
      data: {
        turn_epoch: 4,
        chunk_seq: 0,
        sample_rate: 24000,
        samples: [16384, -16384],
      },
    });
    expect(speakerMock.enqueueSpeakerPayload).toHaveBeenCalledTimes(1);
    const queuedBytes = speakerMock.enqueueSpeakerPayload.mock.calls[0][0] as Uint8Array;
    const queuedParsed = parseSpeakerPayload(queuedBytes);
    expect(queuedParsed?.turnEpoch).toBe(4);
    expect(queuedParsed?.sampleRate).toBe(24000);

    // Kích hoạt callback playback đúng thứ tự của useSpeakerPlayback:
    // onPlaybackStarted (trong scheduleBuffer) trước, rồi onChunkScheduled sau
    speakerMock.__options?.onPlaybackStarted?.();
    expect(engineMock.syncClock).toHaveBeenCalledTimes(1);
    expect(engineMock.startAudioLipSync).toHaveBeenCalledWith(mockAnalyser);

    speakerMock.__options?.onChunkScheduled?.({ startTimeSec: 10.5, durationSec: 0.4 });
    expect(engineMock.scheduleChunk).toHaveBeenCalledWith(10.5, 0.4);
    expect(currentVisemeFromClock()).toBe('nil');

    mockAudioCtx.currentTime = 10.6;
    expect(currentVisemeFromClock()).toBe('aa');

    speakerMock.__options?.onQueueDrained?.();
    expect(engineMock.stopAudioLipSync).toHaveBeenCalledTimes(1);

    // 4. FLUSH (barge_in, min_turn_epoch = 5) → dừng phát ngay và chặn epoch cũ (< 5)
    transport.emitEnvelope(6, {
      type: 'flush',
      data: { min_turn_epoch: 5, reason: 'barge_in' },
    });
    expect(speakerMock.flush).toHaveBeenCalledTimes(1);
    expect(engineMock.flush).toHaveBeenCalledTimes(1);
    expect(engineMock.onBargeIn).toHaveBeenCalledTimes(1);
    expect(currentVisemeFromClock()).toBeNull();

    // Chunk epoch 4 (< 5) phải bị SpeakerEpochGate chặn
    speakerMock.enqueueSpeakerPayload.mockClear();
    engineMock.setVisemeTimeline.mockClear();
    transport.emitEnvelope(7, {
      type: 'speaker_out',
      data: { turn_epoch: 4, chunk_seq: 1, sample_rate: 24000, samples: [100] },
    });
    transport.emitEnvelope(8, {
      type: 'viseme',
      data: { turn_epoch: 4, base_seq_id: 1, visemes: [{ v: 'nil', t_ms: 0 }] },
    });
    expect(speakerMock.enqueueSpeakerPayload).not.toHaveBeenCalled();
    expect(engineMock.setVisemeTimeline).not.toHaveBeenCalled();

    // Chunk epoch 5 (>= 5) được chấp nhận
    transport.emitEnvelope(9, {
      type: 'speaker_out',
      data: { turn_epoch: 5, chunk_seq: 0, sample_rate: 24000, samples: [200] },
    });
    expect(speakerMock.enqueueSpeakerPayload).toHaveBeenCalledTimes(1);

    expect(observedRimStates).toEqual(['listen', 'think', 'speak']);

    // STATE interrupted → idle + flush, sau đó về listen trước unmount để kiểm reset idle
    speakerMock.flush.mockClear();
    engineMock.flush.mockClear();
    transport.emitEnvelope(10, { type: 'state', data: { state: 'interrupted', turn_epoch: 5 } });
    expect(getAvatarRimState()).toBe('idle');
    expect(speakerMock.flush).toHaveBeenCalledTimes(1);
    expect(engineMock.flush).toHaveBeenCalledTimes(1);

    transport.emitEnvelope(11, { type: 'state', data: { state: 'listening', turn_epoch: 5 } });
    expect(getAvatarRimState()).toBe('listen');

    wrapper.unmount();
    expect(transport.state).toBe('disconnected');
    expect(speakerMock.close).toHaveBeenCalledTimes(1);
    expect(getAvatarRimState()).toBe('idle');
    stopRimWatch();
  });

  it('CupApp đọc token từ <meta name="liva-cup-token">, bỏ qua ?token= trên URL và mở WebSocket qua subprotocol', async () => {
    const origUrl = window.location.pathname + window.location.search;
    window.history.replaceState(null, '', '/cup.html?token=wrong-url-token');

    const meta = document.createElement('meta');
    meta.setAttribute('name', 'liva-cup-token');
    meta.setAttribute('content', 'feedface00112233');
    document.head.appendChild(meta);

    const calls: Array<{ url: string; protocols: string[] }> = [];
    const sent: Array<string | Uint8Array> = [];

    class StubGlobalWebSocket {
      binaryType = 'blob';
      protocol = 'liva-cup-v1';
      onopen: ((ev: Event) => void) | null = null;
      onmessage: ((ev: MessageEvent) => void) | null = null;
      onerror: ((ev: Event) => void) | null = null;
      onclose: ((ev: CloseEvent) => void) | null = null;

      constructor(url: string, protocols: string[] = []) {
        calls.push({ url, protocols });
        queueMicrotask(() => {
          this.onopen?.(new Event('open'));
        });
      }

      send(data: string | Uint8Array): void {
        sent.push(data);
      }

      close(): void {
        this.onclose?.(new Event('close') as unknown as CloseEvent);
      }
    }

    vi.stubGlobal('WebSocket', StubGlobalWebSocket);
    try {
      const wrapper = mount(CupApp, {
        global: {
          stubs: {
            VRMEngine: VRMEngineStub,
          },
        },
      });

      await new Promise((r) => setTimeout(r, 10));
      expect(calls).toEqual([
        {
          url: 'ws://127.0.0.1:9444/ws',
          protocols: ['liva-cup-v1', 'liva-token.feedface00112233'],
        },
      ]);
      expect(sent.map((item) => JSON.parse(String(item)))).toEqual([{ type: 'get_status' }]);
      wrapper.unmount();
    } finally {
      meta.remove();
      vi.unstubAllGlobals();
      window.history.replaceState(null, '', origUrl || '/');
    }
  });
});

function makeMockFaceTracking(): {
  api: UseFaceTrackingReturn;
  faceData: ReturnType<typeof ref<FaceTrackingData>>;
  isTracking: ReturnType<typeof ref<boolean>>;
  startTracking: ReturnType<typeof vi.fn>;
  stopTracking: ReturnType<typeof vi.fn>;
  captureFrame: ReturnType<typeof vi.fn>;
} {
  const faceData = ref<FaceTrackingData>(defaultFaceData());
  const isTracking = ref(false);
  const isCameraReady = ref(false);
  const startTracking = vi.fn(async () => {
    isCameraReady.value = true;
    isTracking.value = true;
  });
  const stopTracking = vi.fn(() => {
    isTracking.value = false;
    isCameraReady.value = false;
  });
  const captureFrame = vi.fn(() => 'data:image/jpeg;base64,NEVER_SEND');
  return {
    api: { faceData, isTracking, isCameraReady, startTracking, stopTracking, captureFrame },
    faceData,
    isTracking,
    startTracking,
    stopTracking,
    captureFrame,
  };
}

describe('CupApp.vue — D20 phần 2 (trạng thái nối, ngủ/tối dần, nút nói/tắt mic, PRESENCE)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetVisemes();
    setVisemeClock(null);
    setAvatarRimState('idle');
  });

  it('hiển thị đủ 4 trạng thái nối, cho nhân vật ngủ & tối dần khi mất LIVA và tự tỉnh khi nối lại', async () => {
    const transport = new MockCupTransport();
    const ft = makeMockFaceTracking();
    const wrapper = mount(CupApp, {
      props: { transport, faceTracking: ft.api },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });

    await Promise.resolve();
    await Promise.resolve();
    await nextTick();

    // 1. Đang nối (chưa nhận status từ bridge)
    const statusBar = wrapper.get('[data-testid="cup-status-bar"]');
    expect(statusBar.attributes('data-ui-state')).toBe('connecting');
    expect(wrapper.find('[data-testid="cup-sleep-overlay"]').exists()).toBe(false);

    // 2. Chưa ghép đôi
    transport.emitControl({ type: 'status', connection: 'unpaired', paired: false });
    await nextTick();
    expect(statusBar.attributes('data-ui-state')).toBe('unpaired');
    expect(statusBar.attributes('data-paired')).toBe('false');
    expect(wrapper.get('[data-testid="cup-paired-pill"]').text()).toContain('Chưa ghép đôi');

    // 3. Đã ghép đôi & đã nối
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      server_host: '192.168.1.25',
      server_port: 9443,
    });
    await nextTick();
    expect(statusBar.attributes('data-ui-state')).toBe('connected');
    expect(statusBar.attributes('data-paired')).toBe('true');
    expect(wrapper.get('[data-testid="cup-frame"]').classes()).not.toContain('cup-frame--sleeping');
    expect(wrapper.find('[data-testid="cup-sleep-overlay"]').exists()).toBe(false);

    // 4. Có audio đang phát rồi mất kết nối LIVA (reconnecting) -> ngủ + màn tối dần + biểu cảm relaxed + flush loa
    transport.emitEnvelope(1, {
      type: 'speaker_out',
      data: { turn_epoch: 1, chunk_seq: 0, sample_rate: 24000, samples: [100, -100] },
    });
    transport.emitControl({
      type: 'status',
      connection: 'reconnecting',
      paired: true,
      attempt: 2,
      backoff_ms: 2000,
    });
    await nextTick();
    expect(statusBar.attributes('data-ui-state')).toBe('reconnecting');
    expect(statusBar.attributes('data-sleeping')).toBe('true');
    expect(wrapper.get('[data-testid="cup-frame"]').classes()).toContain('cup-frame--sleeping');
    expect(wrapper.get('[data-testid="cup-sleep-overlay"]').exists()).toBe(true);
    expect(wrapper.get('[data-testid="cup-connection-pill"]').text()).toContain('Lần thử #2');
    expect(engineMock.setExpression).toHaveBeenCalledWith('relaxed');
    expect(speakerMock.flush).toHaveBeenCalled();

    // 5. Nối lại thành công -> tự tỉnh (neutral) & bỏ lớp tối
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      server_host: '192.168.1.25',
      server_port: 9443,
    });
    await nextTick();
    expect(statusBar.attributes('data-sleeping')).toBe('false');
    expect(wrapper.get('[data-testid="cup-frame"]').classes()).not.toContain('cup-frame--sleeping');
    expect(wrapper.find('[data-testid="cup-sleep-overlay"]').exists()).toBe(false);
    expect(engineMock.setExpression).toHaveBeenLastCalledWith('neutral');

    wrapper.unmount();
  });

  it('nút nói hỗ trợ bấm để nói, giữ để tắt mic (cả màn hình lẫn phím Space) và chặn MIC_IN khi tắt mic hoặc ngủ', async () => {
    vi.useFakeTimers();
    try {
      const transport = new MockCupTransport();
      const ft = makeMockFaceTracking();
      const wrapper = mount(CupApp, {
        props: { transport, faceTracking: ft.api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });

      await Promise.resolve();
      await Promise.resolve();
      transport.emitControl({ type: 'status', connection: 'connected', paired: true });
      await nextTick();

      const btn = wrapper.get('[data-testid="cup-talk-button"]');
      const vm = wrapper.vm as unknown as { sendMicSamples: (samples: number[], ts?: number) => boolean };

      // Idle: không gửi MIC_IN
      expect(btn.attributes('data-mic-mode')).toBe('idle');
      expect(vm.sendMicSamples([100, -100], 1000)).toBe(false);
      expect(transport.sentFrames).toHaveLength(0);

      // Bấm nhanh nút trên màn -> talking -> gửi được MIC_IN
      await btn.trigger('pointerdown');
      vi.advanceTimersByTime(100);
      await btn.trigger('pointerup');
      await nextTick();
      expect(btn.attributes('data-mic-mode')).toBe('talking');
      expect(vm.sendMicSamples([120, -120], 1020)).toBe(true);
      expect(transport.sentFrames).toHaveLength(1);
      expect(transport.sentFrames[0].message.type).toBe('mic_in');

      // Giữ Space >= 650 ms -> muted -> chặn MIC_IN
      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Space' }));
      vi.advanceTimersByTime(HOLD_TO_MUTE_MS);
      await nextTick();
      expect(btn.attributes('data-mic-mode')).toBe('muted');
      window.dispatchEvent(new KeyboardEvent('keyup', { code: 'Space' }));
      await nextTick();
      expect(btn.attributes('data-mic-mode')).toBe('muted');
      expect(vm.sendMicSamples([200, -200], 1040)).toBe(false);
      expect(transport.sentFrames).toHaveLength(1);

      // Bấm nhanh Space khi đang muted -> bật nói lại
      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Space' }));
      vi.advanceTimersByTime(80);
      window.dispatchEvent(new KeyboardEvent('keyup', { code: 'Space' }));
      await nextTick();
      expect(btn.attributes('data-mic-mode')).toBe('talking');

      // Mất kết nối LIVA (ngủ) -> tự tắt chế độ nói và chặn MIC_IN
      transport.emitControl({ type: 'status', connection: 'reconnecting', paired: true, attempt: 1 });
      await nextTick();
      expect(btn.attributes('data-mic-mode')).toBe('idle');
      expect(vm.sendMicSamples([300, -300], 1060)).toBe(false);

      wrapper.unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it('gửi sự kiện PRESENCE từ useFaceTracking theo debounce 500 ms / 15 000 ms và tuyệt đối không chụp/gửi ảnh', async () => {
    vi.useFakeTimers();
    try {
      const transport = new MockCupTransport();
      const ft = makeMockFaceTracking();
      const wrapper = mount(CupApp, {
        props: { transport, faceTracking: ft.api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });

      await Promise.resolve();
      await Promise.resolve();
      transport.emitControl({ type: 'status', connection: 'connected', paired: true });
      await nextTick();

      // Bật camera nhận diện mặt cục bộ
      await wrapper.get('[data-testid="cup-presence-toggle"]').trigger('click');
      await Promise.resolve();
      await nextTick();
      expect(ft.startTracking).toHaveBeenCalledTimes(1);

      // Phát hiện mặt: 499 ms chưa bắn, 500 ms bắn PRESENCE present
      ft.faceData.value = { ...defaultFaceData(), isDetected: true, confidence: 0.91 };
      await nextTick();
      vi.advanceTimersByTime(PRESENCE_ENTER_DEBOUNCE_MS - 1);
      expect(transport.sentFrames).toHaveLength(0);

      vi.advanceTimersByTime(1);
      await nextTick();
      expect(transport.sentFrames).toHaveLength(1);
      expect(transport.sentFrames[0].message).toMatchObject({
        type: 'presence',
        data: { state: 'present', source: 'vision', confidence: 0.91 },
      });
      expect(wrapper.get('[data-testid="cup-presence-toggle"]').attributes('data-presence')).toBe('present');

      // Mất mặt < 15 000 ms chưa bắn; đủ 15 000 ms bắn PRESENCE away
      ft.faceData.value = { ...defaultFaceData(), isDetected: false, confidence: 0 };
      await nextTick();
      vi.advanceTimersByTime(PRESENCE_AWAY_DEBOUNCE_MS - 1);
      expect(transport.sentFrames).toHaveLength(1);

      vi.advanceTimersByTime(1);
      await nextTick();
      expect(transport.sentFrames).toHaveLength(2);
      expect(transport.sentFrames[1].message).toMatchObject({
        type: 'presence',
        data: { state: 'away', source: 'vision' },
      });
      expect(wrapper.get('[data-testid="cup-presence-toggle"]').attributes('data-presence')).toBe('away');

      // Bảo mật quyền riêng tư: chỉ gửi sự kiện, không bao giờ gọi captureFrame hay đính ảnh
      expect(ft.captureFrame).not.toHaveBeenCalled();
      for (const frame of transport.sentFrames) {
        expect(frame.message.type).toBe('presence');
        expect(JSON.stringify(frame.message)).not.toContain('image');
        expect(JSON.stringify(frame.message)).not.toContain('base64');
      }

      wrapper.unmount();
      expect(ft.stopTracking).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('CupApp.vue — D21 MCP UI Delegate (QD-D21-CUP-MCP Phương án C)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetVisemes();
    setVisemeClock(null);
    setAvatarRimState('idle');
  });

  it('nhận mcp_ui_request (set_expression, get_ui_status, camera_notice) và trả mcp_ui_response; từ chối set_expression khi đang ngủ', async () => {
    const transport = new MockCupTransport();
    const ft = makeMockFaceTracking();
    const wrapper = mount(CupApp, {
      props: { transport, faceTracking: ft.api },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });

    await Promise.resolve();
    await Promise.resolve();
    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();

    // 1. set_expression hợp lệ -> gọi VRMEngine.setExpression và phản hồi ok: true
    transport.emitControl({
      type: 'mcp_ui_request',
      req_id: 'req-expr-1',
      action: 'set_expression',
      params: { emotion: 'happy', intensity: 0.9, hold_ms: 5000 },
    });
    await Promise.resolve();
    await nextTick();
    expect(engineMock.setExpression).toHaveBeenLastCalledWith('happy', 0.9, 5000);
    expect(transport.sentControls).toContainEqual({
      type: 'mcp_ui_response',
      req_id: 'req-expr-1',
      ok: true,
      result: { emotion: 'happy', intensity: 0.9, hold_ms: 5000, applied: true },
    });

    // 2. get_ui_status phản ánh biểu cảm hiện tại và cờ camera tắt cứng ở v1
    transport.emitControl({
      type: 'mcp_ui_request',
      req_id: 'req-status-1',
      action: 'get_ui_status',
    });
    await Promise.resolve();
    expect(transport.sentControls).toContainEqual({
      type: 'mcp_ui_response',
      req_id: 'req-status-1',
      ok: true,
      result: {
        sleeping: false,
        connection_state: 'connected',
        paired: true,
        presence_state: 'unknown',
        active_expression: 'happy',
        camera_tool_enabled: false,
        camera_notice_visible: false,
        shutter_closed: false,
      },
    });

    // 3. camera_notice -> hiện biểu ngữ cảnh báo riêng tư [data-testid="cup-camera-notice"] và ẩn lại khi visible=false
    expect(wrapper.find('[data-testid="cup-camera-notice"]').exists()).toBe(false);
    transport.emitControl({
      type: 'mcp_ui_request',
      req_id: 'req-notice-on',
      action: 'camera_notice',
      params: { visible: true, phase: 'capturing', message: 'Đang chụp ảnh theo yêu cầu…' },
    });
    await Promise.resolve();
    await nextTick();
    const banner = wrapper.get('[data-testid="cup-camera-notice"]');
    expect(banner.attributes('role')).toBe('alert');
    expect(banner.attributes('data-phase')).toBe('capturing');
    expect(banner.text()).toContain('Đang chụp ảnh theo yêu cầu');

    transport.emitControl({
      type: 'mcp_ui_request',
      req_id: 'req-notice-off',
      action: 'camera_notice',
      params: { visible: false },
    });
    await Promise.resolve();
    await nextTick();
    expect(wrapper.find('[data-testid="cup-camera-notice"]').exists()).toBe(false);

    // 4. capture_frame ở cấu hình mặc định v1 -> bị từ chối cứng TOOL_DISABLED_IN_V1
    transport.emitControl({
      type: 'mcp_ui_request',
      req_id: 'req-cap-v1',
      action: 'capture_frame',
    });
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    expect(transport.sentControls).toContainEqual(
      expect.objectContaining({
        type: 'mcp_ui_response',
        req_id: 'req-cap-v1',
        ok: false,
        error_code: 'TOOL_DISABLED_IN_V1',
      }),
    );
    expect(ft.captureFrame).not.toHaveBeenCalled();

    // 5. Khi mất kết nối LIVA (sleeping) -> từ chối set_expression với CUP_SLEEPING
    engineMock.setExpression.mockClear();
    transport.emitControl({
      type: 'status',
      connection: 'reconnecting',
      paired: true,
      attempt: 1,
    });
    await nextTick();
    engineMock.setExpression.mockClear();

    transport.emitControl({
      type: 'mcp_ui_request',
      req_id: 'req-expr-sleep',
      action: 'set_expression',
      params: { emotion: 'surprised' },
    });
    await Promise.resolve();
    expect(engineMock.setExpression).not.toHaveBeenCalled();
    expect(transport.sentControls).toContainEqual(
      expect.objectContaining({
        type: 'mcp_ui_response',
        req_id: 'req-expr-sleep',
        ok: false,
        error_code: 'CUP_SLEEPING',
      }),
    );

    wrapper.unmount();
  });

  it('GĐ5 opt-in (cameraToolEnabled=true): bật biểu ngữ riêng tư trước khi chụp, trả ảnh JPEG, ẩn lại sau chụp; PRESENCE không tự kích chụp', async () => {
    vi.useFakeTimers();
    try {
      const transport = new MockCupTransport();
      const ft = makeMockFaceTracking();
      let noticeWasVisibleAtCapture = false;

      const capturePhotoFrame = vi.fn(async () => {
        noticeWasVisibleAtCapture = wrapper.find('[data-testid="cup-camera-notice"]').exists();
        return {
          mimeType: 'image/jpeg' as const,
          base64: 'QUJDRA==',
          width: 640,
          height: 480,
          bytes: 4,
        };
      });

      const wrapper = mount(CupApp, {
        props: {
          transport,
          faceTracking: ft.api,
          cameraToolEnabled: true,
          capturePhotoFrame,
        },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });

      await Promise.resolve();
      await Promise.resolve();
      transport.emitControl({ type: 'status', connection: 'connected', paired: true });
      await nextTick();

      // Bật nhận diện mặt PRESENCE: tuyệt đối không tự gọi capturePhotoFrame
      await wrapper.get('[data-testid="cup-presence-toggle"]').trigger('click');
      ft.faceData.value = { ...defaultFaceData(), isDetected: true, confidence: 0.95 };
      await nextTick();
      vi.advanceTimersByTime(PRESENCE_ENTER_DEBOUNCE_MS);
      await nextTick();
      expect(capturePhotoFrame).not.toHaveBeenCalled();
      expect(ft.captureFrame).not.toHaveBeenCalled();

      // Gửi yêu cầu chụp tường minh từ bridge
      transport.emitControl({
        type: 'mcp_ui_request',
        req_id: 'req-photo-1',
        action: 'capture_frame',
        params: { max_width: 640, quality: 75 },
      });
      await Promise.resolve();
      await nextTick();

      // Trong 500 ms cảnh báo đầu: biểu ngữ ĐÃ hiện, camera CHƯA chụp
      expect(wrapper.find('[data-testid="cup-camera-notice"]').exists()).toBe(true);
      expect(capturePhotoFrame).not.toHaveBeenCalled();

      // Hết 500 ms cảnh báo -> chụp 1 khung, trả kết quả và ẩn biểu ngữ
      await vi.advanceTimersByTimeAsync(500);
      await nextTick();
      expect(capturePhotoFrame).toHaveBeenCalledTimes(1);
      expect(noticeWasVisibleAtCapture).toBe(true);
      expect(wrapper.find('[data-testid="cup-camera-notice"]').exists()).toBe(false);
      expect(transport.sentControls).toContainEqual(
        expect.objectContaining({
          type: 'mcp_ui_response',
          req_id: 'req-photo-1',
          ok: true,
          result: expect.objectContaining({
            mime_type: 'image/jpeg',
            data_base64: 'QUJDRA==',
            width: 640,
            height: 480,
            bytes: 4,
          }),
        }),
      );

      wrapper.unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it('M34: hiện biểu ngữ "Mic đang tắt", tắt đèn đang nghe và chặn gửi MIC_IN khi cầu nối báo mic_muted=true', async () => {
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: { transport },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });

    await Promise.resolve();
    await Promise.resolve();

    // 1. Kết nối bình thường, mic mở -> chưa có biểu ngữ "Mic đang tắt"
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      mic_muted: false,
    });
    transport.emitEnvelope(1, { type: 'state', data: { state: 'listening', turn_epoch: 1 } });
    await nextTick();

    expect(wrapper.find('[data-testid="cup-mic-muted-banner"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(true);

    // Mở nói ở UI và xác nhận gửi được khung MIC_IN khi chưa bị khoá phần cứng
    const talkBtn = wrapper.get('[data-testid="cup-talk-button"]');
    await talkBtn.trigger('pointerdown');
    await talkBtn.trigger('pointerup');
    await nextTick();

    const vm = wrapper.vm as unknown as {
      sendMicSamples: (samples: number[], ts?: number) => boolean;
      isBridgeMicMuted: boolean;
      isMicMuted: boolean;
    };
    expect(vm.sendMicSamples([100, -100], 1000)).toBe(true);
    expect(transport.sentFrames.filter((f) => f.message.type === 'mic_in')).toHaveLength(1);

    // 2. Cầu nối báo mic_muted=true (nút trên đế được bấm) -> hiện biểu ngữ "Mic đang tắt",
    // tắt đèn "Đang nghe", chuyển nút nói về muted và chặn sendMicSamples
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      mic_muted: true,
    });
    await nextTick();

    const banner = wrapper.find('[data-testid="cup-mic-muted-banner"]');
    expect(banner.exists()).toBe(true);
    expect(banner.attributes('data-source')).toBe('hardware');
    expect(banner.text()).toContain('Mic đang tắt');
    expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(false);
    expect(talkBtn.attributes('data-mic-mode')).toBe('muted');
    expect(talkBtn.text()).toContain('Mic đang tắt');
    expect(vm.isBridgeMicMuted).toBe(true);
    expect(vm.isMicMuted).toBe(true);
    expect(vm.sendMicSamples([200, -200], 1020)).toBe(false);
    expect(transport.sentFrames.filter((f) => f.message.type === 'mic_in')).toHaveLength(1);

    // 3. Bấm lại nút trên đế (mic_muted=false) -> ẩn biểu ngữ, đèn nghe hoạt động trở lại
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      mic_muted: false,
    });
    await nextTick();

    expect(wrapper.find('[data-testid="cup-mic-muted-banner"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(true);
    expect(vm.isBridgeMicMuted).toBe(false);

    wrapper.unmount();
  });
});

describe('CupApp.vue — M32 ACK_PLAYING & loopback WebSocket URL', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetVisemes();
    setVisemeClock(null);
    setAvatarRimState('idle');
  });

  it('gửi ACK_PLAYING đúng (turn_epoch, played_seq_id) khi SPEAKER_OUT được xếp lịch và xoá hàng chờ khi FLUSH', async () => {
    const transport = new MockCupTransport();
    const ft = makeMockFaceTracking();
    const wrapper = mount(CupApp, {
      props: { transport, faceTracking: ft.api },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });

    await Promise.resolve();
    await Promise.resolve();
    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();

    // Nhận 2 gói SPEAKER_OUT (turn_epoch=5, chunk_seq=0..1)
    for (const chunkSeq of [0, 1]) {
      transport.emitEnvelope(200 + chunkSeq, {
        type: 'speaker_out',
        data: {
          turn_epoch: 5,
          chunk_seq: chunkSeq,
          sample_rate: 24000,
          samples: [4000, -4000],
        },
      });
    }

    // Xếp lịch chunk 0 -> phát ACK_PLAYING(turn_epoch=5, played_seq_id=0)
    speakerMock.__options?.onChunkScheduled?.({ startTimeSec: 1.0, durationSec: 0.08 });
    expect(transport.sentFrames).toHaveLength(1);
    expect(transport.sentFrames[0].message).toEqual({
      type: 'ack_playing',
      data: { turn_epoch: 5, played_seq_id: 0 },
    });

    // FLUSH nâng min_turn_epoch = 6 -> xoá sạch chunk chờ (chunk 1) để không gửi ack lỗi thời
    transport.emitEnvelope(205, {
      type: 'flush',
      data: { min_turn_epoch: 6, reason: 'barge_in' },
    });
    speakerMock.__options?.onChunkScheduled?.({ startTimeSec: 1.1, durationSec: 0.08 });
    expect(transport.sentFrames).toHaveLength(1);

    wrapper.unmount();
  });

  it('bỏ qua SPEAKER_OUT rỗng/sample_rate<=0 để không lệch hàng chờ ACK_PLAYING', async () => {
    const transport = new MockCupTransport();
    const ft = makeMockFaceTracking();
    const wrapper = mount(CupApp, {
      props: { transport, faceTracking: ft.api },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });

    await Promise.resolve();
    await Promise.resolve();
    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();

    // Gói rỗng / sample_rate<=0 đi thẳng qua handleEnvelope không được phép chèn vào pendingSpeakerAcks
    const vm = wrapper.vm as unknown as {
      handleEnvelope: (env: {
        header: { version: number; frameType: number; seqId: number };
        message: {
          type: 'speaker_out';
          data: { turn_epoch: number; chunk_seq: number; sample_rate: number; samples: number[] };
        };
      }) => void;
    };
    vm.handleEnvelope({
      header: { version: 1, frameType: 0x02, seqId: 300 },
      message: {
        type: 'speaker_out',
        data: { turn_epoch: 7, chunk_seq: 0, sample_rate: 24000, samples: [] },
      },
    });
    vm.handleEnvelope({
      header: { version: 1, frameType: 0x02, seqId: 301 },
      message: {
        type: 'speaker_out',
        data: { turn_epoch: 7, chunk_seq: 99, sample_rate: 0, samples: [1000] },
      },
    });
    // Gói hợp lệ tiếp theo (chunk_seq=1)
    transport.emitEnvelope(302, {
      type: 'speaker_out',
      data: {
        turn_epoch: 7,
        chunk_seq: 1,
        sample_rate: 24000,
        samples: [2000, -2000],
      },
    });

    speakerMock.__options?.onChunkScheduled?.({ startTimeSec: 1.0, durationSec: 0.05 });
    expect(transport.sentFrames).toHaveLength(1);
    expect(transport.sentFrames[0].message).toEqual({
      type: 'ack_playing',
      data: { turn_epoch: 7, played_seq_id: 1 },
    });

    wrapper.unmount();
  });

  it('suy diễn URL ws://127.0.0.1:<port>/ws từ window.location khi bridge phục vụ trực tiếp trên loopback', async () => {
    const meta = document.createElement('meta');
    meta.setAttribute('name', 'liva-cup-token');
    meta.setAttribute('content', 'abcdef0123456789');
    document.head.appendChild(meta);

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
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: new URL('http://127.0.0.1:41999/cup.html'),
      });
      vi.stubGlobal(
        'WebSocket',
        vi.fn(function (url: string, protocols: string[]) {
          mockWsFactory(url, protocols);
          return fakeWs;
        }),
      );

      const ft = makeMockFaceTracking();
      const wrapper = mount(CupApp, {
        props: { faceTracking: ft.api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });

      expect(mockWsFactory).toHaveBeenCalledWith(
        'ws://127.0.0.1:41999/ws',
        ['liva-cup-v1', 'liva-token.abcdef0123456789'],
      );
      wrapper.unmount();
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: origLocation,
      });
      vi.unstubAllGlobals();
      meta.remove();
    }
  });

  it('không gọi getUserMedia khi nút phần cứng đang khoá mic (mic_muted=true) và dừng ngay track khi mic_muted chuyển true', async () => {
    vi.useFakeTimers();
    const trackStop = vi.fn();
    const fakeStream = {
      getTracks: () => [{ stop: trackStop }],
    } as unknown as MediaStream;
    const getUserMedia = vi.fn(async () => fakeStream);
    const origMediaDevices = navigator.mediaDevices;

    const fakeProcessor = {
      onaudioprocess: null as ((e: AudioProcessingEvent) => void) | null,
      connect: vi.fn(),
      disconnect: vi.fn(),
    };
    const fakeGain = {
      gain: { value: 1 },
      connect: vi.fn(),
      disconnect: vi.fn(),
    };
    const fakeSource = {
      connect: vi.fn(),
      disconnect: vi.fn(),
    };
    const fakeCtxClose = vi.fn(async () => {});
    class FakeAudioContext {
      sampleRate = 16000;
      destination = {};
      createMediaStreamSource = vi.fn(() => fakeSource);
      createScriptProcessor = vi.fn(() => fakeProcessor);
      createGain = vi.fn(() => fakeGain);
      close = fakeCtxClose;
    }

    try {
      Object.defineProperty(navigator, 'mediaDevices', {
        configurable: true,
        value: { getUserMedia },
      });
      vi.stubGlobal('AudioContext', FakeAudioContext);

      const transport = new MockCupTransport();
      const ft = makeMockFaceTracking();
      const wrapper = mount(CupApp, {
        props: { transport, faceTracking: ft.api },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });

      await Promise.resolve();
      await Promise.resolve();
      transport.emitControl({
        type: 'status',
        connection: 'connected',
        paired: true,
        mic_muted: true,
      });
      await nextTick();

      const btn = wrapper.get('[data-testid="cup-talk-button"]');

      // 1. Khi mic_muted=true: bấm 1 lần lẻ nút nói (hoặc Space) tuyệt đối không được mở getUserMedia
      //    và KHÔNG được chốt ngầm micMode='talking' (chống lỗi tự mở mic khi nhả nút khoá phần cứng — M1).
      await btn.trigger('pointerdown');
      vi.advanceTimersByTime(80);
      await btn.trigger('pointerup');
      await nextTick();
      await Promise.resolve();
      expect(getUserMedia).not.toHaveBeenCalled();

      // 2. Nhả khoá mic phần cứng (mic_muted=false) sau 1 lần bấm lẻ ở trên:
      //    vẫn phải giữ trạng thái idle (không tự bật talking hay gọi getUserMedia).
      transport.emitControl({
        type: 'status',
        connection: 'connected',
        paired: true,
        mic_muted: false,
      });
      await nextTick();
      await Promise.resolve();
      expect(btn.attributes('data-mic-mode')).toBe('idle');
      expect(getUserMedia).not.toHaveBeenCalled();

      // 3. Kiểm tiếp nhánh Space khi khoá mic rồi nhả khoá -> vẫn không chốt talking
      transport.emitControl({
        type: 'status',
        connection: 'connected',
        paired: true,
        mic_muted: true,
      });
      await nextTick();
      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Space' }));
      vi.advanceTimersByTime(80);
      window.dispatchEvent(new KeyboardEvent('keyup', { code: 'Space' }));
      await nextTick();
      await Promise.resolve();
      expect(getUserMedia).not.toHaveBeenCalled();

      transport.emitControl({
        type: 'status',
        connection: 'connected',
        paired: true,
        mic_muted: false,
      });
      await nextTick();
      await Promise.resolve();
      expect(btn.attributes('data-mic-mode')).toBe('idle');
      expect(getUserMedia).not.toHaveBeenCalled();

      // 4. Khi đã mở khoá phần cứng và người dùng chủ động bấm nói -> getUserMedia được gọi đúng 1 lần
      await btn.trigger('pointerdown');
      vi.advanceTimersByTime(80);
      await btn.trigger('pointerup');
      await nextTick();
      await Promise.resolve();
      await Promise.resolve();
      expect(btn.attributes('data-mic-mode')).toBe('talking');
      expect(getUserMedia).toHaveBeenCalledTimes(1);
      expect(trackStop).not.toHaveBeenCalled();

      // 5. Nút phần cứng khoá mic giữa lúc đang nói -> dừng track micro ngay lập tức
      transport.emitControl({
        type: 'status',
        connection: 'connected',
        paired: true,
        mic_muted: true,
      });
      await nextTick();
      await Promise.resolve();
      expect(trackStop).toHaveBeenCalledTimes(1);
      expect(fakeCtxClose).toHaveBeenCalledTimes(1);

      wrapper.unmount();
    } finally {
      Object.defineProperty(navigator, 'mediaDevices', {
        configurable: true,
        value: origMediaDevices,
      });
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  });
});
