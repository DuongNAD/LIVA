import { defineComponent, h, nextTick } from 'vue';
import { mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { getAvatarRimState, setAvatarRimState } from '../../src/composables/useAvatarRimState';
import { MockCupTransport } from '../../src/cup/CupTransport';
import CupApp from '../../src/cup/CupApp.vue';

const speakerMock = {
  flush: vi.fn(),
  stop: vi.fn(),
  close: vi.fn(),
  enqueueSpeakerPayload: vi.fn().mockResolvedValue(undefined),
  getContext: vi.fn(() => ({ currentTime: 1.0 }) as unknown as AudioContext),
  getAnalyser: vi.fn(() => ({ fftSize: 256 }) as unknown as AnalyserNode),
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
  props: ['modelConfig', 'fullScreen', 'screenPos', 'avatarScale', 'renderProfile'],
  setup(_, { expose }) {
    expose(engineMock);
    return () => h('div', { 'data-testid': 'cup-vrm-engine' });
  },
});

describe('CupApp.vue — biểu ngữ trạng thái đang nói / đang nghe / mic tắt (K16)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setAvatarRimState('idle');
  });

  it('hiển thị biểu ngữ "Đang nói" khi nhận STATE: speaking và ẩn khi về idle/listening/muted/ngủ', async () => {
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: { transport },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });

    await nextTick();
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      mic_muted: false,
    });
    await nextTick();

    const frame = wrapper.find('[data-testid="cup-frame"]');
    expect(frame.attributes('data-brain-state')).toBe('idle');
    expect(frame.attributes('data-speaking')).toBe('false');
    expect(wrapper.find('[data-testid="cup-speaking-indicator"]').exists()).toBe(false);

    // 1. STATE: listening -> đèn đang nghe sáng, biểu ngữ đang nói ẩn
    transport.emitEnvelope(1, { type: 'state', data: { state: 'listening', turn_epoch: 1 } });
    await nextTick();
    expect(frame.attributes('data-brain-state')).toBe('listening');
    expect(frame.attributes('data-listening')).toBe('true');
    expect(frame.attributes('data-speaking')).toBe('false');
    expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="cup-speaking-indicator"]').exists()).toBe(false);

    // 2. STATE: speaking -> biểu ngữ "Đang nói" hiển thị, đèn đang nghe ẩn
    transport.emitEnvelope(2, { type: 'state', data: { state: 'speaking', turn_epoch: 1 } });
    await nextTick();
    expect(getAvatarRimState()).toBe('speak');
    expect(frame.attributes('data-brain-state')).toBe('speaking');
    expect(frame.attributes('data-speaking')).toBe('true');
    expect(frame.attributes('data-listening')).toBe('false');
    expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(false);
    const speakingBanner = wrapper.find('[data-testid="cup-speaking-indicator"]');
    expect(speakingBanner.exists()).toBe(true);
    expect(speakingBanner.attributes('data-speaking')).toBe('true');
    expect(speakingBanner.text()).toContain('Đang nói');
    expect(speakingBanner.text()).toContain('Lyra đang trả lời');

    // 3. Khi mic bị tắt cứng trong lúc nói -> biểu ngữ "Mic đang tắt" ưu tiên, không chồng lên biểu ngữ nói
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      mic_muted: true,
    });
    await nextTick();
    expect(wrapper.find('[data-testid="cup-mic-muted-banner"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="cup-speaking-indicator"]').exists()).toBe(false);

    // 4. Mở lại mic -> biểu ngữ "Đang nói" hiện lại trong khi vẫn ở STATE: speaking
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      mic_muted: false,
    });
    await nextTick();
    expect(wrapper.find('[data-testid="cup-speaking-indicator"]').exists()).toBe(true);

    // 5. Về STATE: idle -> biểu ngữ "Đang nói" ẩn sạch
    transport.emitEnvelope(3, { type: 'state', data: { state: 'idle', turn_epoch: 1 } });
    await nextTick();
    expect(frame.attributes('data-brain-state')).toBe('idle');
    expect(frame.attributes('data-speaking')).toBe('false');
    expect(wrapper.find('[data-testid="cup-speaking-indicator"]').exists()).toBe(false);

    wrapper.unmount();
  });
});
