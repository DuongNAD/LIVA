import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { parseSpeakerPayload } from '../../src/utils/speakerFrame';
import { currentVisemeFromClock, resetVisemes, setVisemeClock } from '../../src/utils/phonemeLipSync';
import { MockCupTransport } from '../../src/cup/CupTransport';
import {
  encodeSpeakerPayloadFromBodyLink,
  getCupRimState,
  onCupRimStateChange,
  type CupRimState,
} from '../../src/cup/cupAudioBridge';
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

  it('render nền đen dọc 1080×2400 chỉ có avatar và nối VISEME, STATE, SPEAKER_OUT, FLUSH', async () => {
    const transport = new MockCupTransport();
    const observedRimStates: CupRimState[] = [];
    const unsubRim = onCupRimStateChange((st) => observedRimStates.push(st));

    const wrapper = mount(CupApp, {
      props: { transport },
      global: {
        stubs: {
          VRMEngine: VRMEngineStub,
        },
      },
    });

    await Promise.resolve();
    expect(transport.state).toBe('connected');
    expect(wrapper.find('[data-testid="cup-stage"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="cup-frame"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="cup-vrm-engine"]').exists()).toBe(true);

    // 1. STATE → trạng thái nghe / nghĩ / nói & viền sáng
    transport.emitEnvelope(1, { type: 'state', data: { state: 'listening', turn_epoch: 4 } });
    expect(getCupRimState()).toBe('listen');
    expect(engineMock.setThinking).toHaveBeenLastCalledWith(false);

    transport.emitEnvelope(2, { type: 'state', data: { state: 'thinking', turn_epoch: 4 } });
    expect(getCupRimState()).toBe('think');
    expect(engineMock.setThinking).toHaveBeenLastCalledWith(true);

    transport.emitEnvelope(3, { type: 'state', data: { state: 'speaking', turn_epoch: 4 } });
    expect(getCupRimState()).toBe('speak');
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

    wrapper.unmount();
    expect(transport.state).toBe('disconnected');
    expect(speakerMock.close).toHaveBeenCalledTimes(1);
    expect(getCupRimState()).toBe('idle');
    unsubRim();
  });
});
