import { defineComponent, h, nextTick, ref } from 'vue';
import { mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  defaultFaceData,
  type FaceTrackingData,
  type UseFaceTrackingReturn,
} from '../../src/composables/useFaceTracking';
import { setAvatarRimState } from '../../src/composables/useAvatarRimState';
import { resetVisemes, setVisemeClock } from '../../src/utils/phonemeLipSync';
import { MockCupTransport, type CupControlStatusInbound } from '../../src/cup/CupTransport';
import CupApp from '../../src/cup/CupApp.vue';

const speakerMock = {
  flush: vi.fn(),
  stop: vi.fn(),
  close: vi.fn(),
  enqueueSpeakerPayload: vi.fn().mockResolvedValue(undefined),
  getContext: vi.fn(() => null),
  getAnalyser: vi.fn(() => null),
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

function makeMockFaceTracking(): UseFaceTrackingReturn {
  const faceData = ref<FaceTrackingData>({ ...defaultFaceData });
  return {
    isActive: ref(false),
    isLoading: ref(false),
    error: ref(null),
    faceData,
    start: vi.fn().mockResolvedValue(undefined),
    stop: vi.fn(),
  };
}

describe('K2 CUP-RECONNECT-TEST — CupApp.vue hiển thị "Đang nối lại…" rồi "Đã nối LIVA" không phải ghép đôi lại', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetVisemes();
    setVisemeClock(null);
    setAvatarRimState('idle');
  });

  it('giữ ổn định trạng thái reconnecting ("Đang nối lại…", Đã ghép đôi, ngủ) qua nhiều nhịp backoff có trần rồi chuyển sang "Đã nối LIVA"', async () => {
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: { transport, faceTracking: makeMockFaceTracking() },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });

    await Promise.resolve();
    await Promise.resolve();

    // 1. Đã ghép đôi và đang nối bình thường
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      server_host: '127.0.0.1',
      server_port: 9443,
      server_fp: 'aa'.repeat(32),
      attempt: 0,
      backoff_ms: 0,
    });
    await nextTick();

    const statusBar = wrapper.get('[data-testid="cup-status-bar"]');
    const connPill = wrapper.get('[data-testid="cup-connection-pill"]');
    const pairedPill = wrapper.get('[data-testid="cup-paired-pill"]');

    expect(statusBar.attributes('data-ui-state')).toBe('connected');
    expect(statusBar.attributes('data-paired')).toBe('true');
    expect(statusBar.attributes('data-sleeping')).toBe('false');
    expect(connPill.text()).toContain('Đã nối LIVA');
    expect(pairedPill.text()).toContain('Đã ghép đôi');

    // 2. Chuỗi status thật từ liva-cup-bridge (upstream.rs sau bản sửa K2) khi server khởi động lại / mạng đứt giữa chừng:
    // mọi nhịp thử lại đều giữ `reconnecting` (không nhấp nháy `connecting` hay `unpaired`), backoff tăng và bị kẹp ở trần 500 ms.
    const reconnectSequence: CupControlStatusInbound[] = [
      {
        type: 'status',
        connection: 'reconnecting',
        paired: true,
        server_host: '127.0.0.1',
        server_port: 9443,
        server_fp: 'aa'.repeat(32),
        attempt: 0,
        backoff_ms: 250,
      },
      {
        type: 'status',
        connection: 'reconnecting',
        paired: true,
        server_host: '127.0.0.1',
        server_port: 9443,
        server_fp: 'aa'.repeat(32),
        attempt: 1,
        backoff_ms: 0,
      },
      {
        type: 'status',
        connection: 'reconnecting',
        paired: true,
        server_host: '127.0.0.1',
        server_port: 9443,
        server_fp: 'aa'.repeat(32),
        attempt: 1,
        backoff_ms: 420,
      },
      {
        type: 'status',
        connection: 'reconnecting',
        paired: true,
        server_host: '127.0.0.1',
        server_port: 9443,
        server_fp: 'aa'.repeat(32),
        attempt: 2,
        backoff_ms: 500,
      },
    ];

    for (const ev of reconnectSequence) {
      transport.emitControl(ev);
      await nextTick();
      expect(statusBar.attributes('data-ui-state')).toBe('reconnecting');
      expect(statusBar.attributes('data-paired')).toBe('true');
      expect(statusBar.attributes('data-sleeping')).toBe('true');
      expect(connPill.text()).toContain('Đang nối lại…');
      expect(pairedPill.text()).toContain('Đã ghép đôi');
      if (ev.attempt && ev.attempt > 0) {
        expect(connPill.text()).toContain(`Lần thử #${ev.attempt}`);
      }
    }

    // Không tự gửi bất kỳ lệnh pair_begin / pair_submit / unpair nào trong suốt quá trình nối lại
    expect(
      transport.sentControls.filter((c) => c.type === 'pair_begin' || c.type === 'pair_submit' || c.type === 'unpair'),
    ).toHaveLength(0);

    // 3. Server bật lại / mạng hồi phục -> tự chuyển về "Đã nối LIVA", tự tỉnh (neutral)
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      server_host: '127.0.0.1',
      server_port: 9443,
      server_fp: 'aa'.repeat(32),
      attempt: 0,
      backoff_ms: 0,
    });
    await nextTick();

    expect(statusBar.attributes('data-ui-state')).toBe('connected');
    expect(statusBar.attributes('data-paired')).toBe('true');
    expect(statusBar.attributes('data-sleeping')).toBe('false');
    expect(connPill.text()).toContain('Đã nối LIVA');
    expect(pairedPill.text()).toContain('Đã ghép đôi');
    expect(engineMock.setExpression).toHaveBeenLastCalledWith('neutral');

    wrapper.unmount();
  });
});
