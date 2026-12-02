import { defineComponent, h, nextTick, ref } from 'vue';
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { defaultFaceData, type FaceTrackingData, type UseFaceTrackingReturn } from '../../src/composables/useFaceTracking';
import { setAvatarRimState } from '../../src/composables/useAvatarRimState';
import { resetVisemes, setVisemeClock } from '../../src/utils/phonemeLipSync';
import { MockCupTransport } from '../../src/cup/CupTransport';
import { deriveCupUiState } from '../../src/cup/cupConnectionState';
import {
  buildCupInfoSnapshot,
  CUP_APP_VERSION,
  CUP_PROTOCOL_VERSION,
  CupInfoGestureDetector,
  deriveCupListeningIndicator,
  formatShortFingerprint,
  INFO_SWIPE_MIN_DISTANCE_PX,
  INFO_TRIPLE_TAP_WINDOW_MS,
  resolveInfoShortcutAction,
  sanitizeHostDisplay,
} from '../../src/cup/cupInfoPanel';
import { PRESENCE_AWAY_DEBOUNCE_MS, PRESENCE_ENTER_DEBOUNCE_MS } from '../../src/cup/cupPresence';
import {
  CupScreenDimmerController,
  DEFAULT_AWAY_DEEP_DIM_MS,
  DEFAULT_AWAY_DIM_START_MS,
  DIM_LEVEL_BRIGHTNESS,
  type CupScreenDimSnapshot,
} from '../../src/cup/cupScreenDimmer';
import { HOLD_TO_MUTE_MS } from '../../src/cup/cupTalkButton';
import CupApp from '../../src/cup/CupApp.vue';

const speakerMock = {
  flush: vi.fn(),
  stop: vi.fn(),
  close: vi.fn(),
  enqueueSpeakerPayload: vi.fn().mockResolvedValue(undefined),
  getContext: vi.fn(() => ({ currentTime: 1.0 } as unknown as AudioContext)),
  getAnalyser: vi.fn(() => ({ fftSize: 256 } as unknown as AnalyserNode)),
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

function dispatchPointer(
  el: Element,
  type: 'pointerdown' | 'pointerup' | 'pointercancel',
  clientX: number,
  clientY: number,
): void {
  const Ctor = typeof PointerEvent !== 'undefined' ? PointerEvent : MouseEvent;
  el.dispatchEvent(new Ctor(type, { bubbles: true, cancelable: true, clientX, clientY }));
}

function makeMockFaceTracking(): {
  api: UseFaceTrackingReturn;
  faceData: ReturnType<typeof ref<FaceTrackingData>>;
  isTracking: ReturnType<typeof ref<boolean>>;
  startTracking: ReturnType<typeof vi.fn>;
  stopTracking: ReturnType<typeof vi.fn>;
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
  };
}

describe('D27 — CupScreenDimmerController (tối dần theo PRESENCE và sáng lại)', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('tối dần qua 2 nấc (dimming -> dimmed) khi vắng lâu và sáng lại ngay khi có người', () => {
    const history: CupScreenDimSnapshot[] = [];
    const dimmer = new CupScreenDimmerController({
      onChange: (snap) => history.push(snap),
    });

    expect(dimmer.getSnapshot()).toEqual({
      level: 'bright',
      brightness: DIM_LEVEL_BRIGHTNESS.bright,
      isDimmed: false,
      reason: 'active',
    });

    dimmer.updatePresence('away');
    // Chưa tới mốc dimStartDelayMs -> vẫn sáng
    vi.advanceTimersByTime(DEFAULT_AWAY_DIM_START_MS - 1);
    expect(dimmer.getSnapshot().level).toBe('bright');

    // Gọi lặp `away` không đặt lại đồng hồ đang chạy
    dimmer.updatePresence('away');

    // Đúng mốc dimStartDelayMs -> tối nhẹ (`dimming`)
    vi.advanceTimersByTime(1);
    expect(dimmer.getSnapshot()).toEqual({
      level: 'dimming',
      brightness: DIM_LEVEL_BRIGHTNESS.dimming,
      isDimmed: true,
      reason: 'away_prolonged',
    });

    // Đúng mốc deepDimDelayMs -> tối sâu (`dimmed`)
    vi.advanceTimersByTime(DEFAULT_AWAY_DEEP_DIM_MS - DEFAULT_AWAY_DIM_START_MS);
    expect(dimmer.getSnapshot()).toEqual({
      level: 'dimmed',
      brightness: DIM_LEVEL_BRIGHTNESS.dimmed,
      isDimmed: true,
      reason: 'away_prolonged',
    });

    // Có người quay lại (`present`) -> sáng lại ngay và không tự tối lại
    dimmer.updatePresence('present');
    expect(dimmer.getSnapshot()).toEqual({
      level: 'bright',
      brightness: DIM_LEVEL_BRIGHTNESS.bright,
      isDimmed: false,
      reason: 'active',
    });
    vi.advanceTimersByTime(DEFAULT_AWAY_DEEP_DIM_MS * 3);
    expect(dimmer.getSnapshot().level).toBe('bright');

    expect(history.map((s) => s.level)).toEqual(['dimming', 'dimmed', 'bright']);
    dimmer.dispose();
  });

  it('wakeByInteraction sáng màn ngay và hẹn tối lại nếu vẫn vắng; unknown trả về sáng hẳn', () => {
    const dimmer = new CupScreenDimmerController({
      dimStartDelayMs: 5_000,
      deepDimDelayMs: 10_000,
    });

    dimmer.updatePresence('away');
    vi.advanceTimersByTime(10_000);
    expect(dimmer.getSnapshot().level).toBe('dimmed');

    // Chạm màn hình -> sáng lại ngay
    dimmer.wakeByInteraction();
    expect(dimmer.getSnapshot().level).toBe('bright');

    // Vì vẫn đang `away`, sau 5 s tối nhẹ trở lại
    vi.advanceTimersByTime(5_000);
    expect(dimmer.getSnapshot().level).toBe('dimming');

    // Tắt camera theo dõi (`unknown`) -> sáng hẳn và huỷ đếm
    dimmer.updatePresence('unknown');
    expect(dimmer.getSnapshot().level).toBe('bright');
    vi.advanceTimersByTime(20_000);
    expect(dimmer.getSnapshot().level).toBe('bright');
    dimmer.dispose();
  });
});

describe('D27 — Logic đèn báo đang nghe, thông tin Cốc và cử chỉ mở bảng thông tin', () => {
  it('deriveCupListeningIndicator bật khi mic mở hoặc STATE=listening, tắt hẳn khi muted/ngủ', () => {
    expect(
      deriveCupListeningIndicator({
        micMode: 'talking',
        brainState: 'idle',
        isSleeping: false,
        connectionState: 'connected',
      }),
    ).toMatchObject({ active: true, micOpen: true, source: 'mic', label: 'Đang nghe', detail: 'Mic đang mở' });

    expect(
      deriveCupListeningIndicator({
        micMode: 'talking',
        brainState: null,
        isSleeping: false,
        connectionState: 'connecting',
      }),
    ).toMatchObject({ active: true, micOpen: true, source: 'mic', detail: 'Mic đang mở · chờ nối LIVA' });

    expect(
      deriveCupListeningIndicator({
        micMode: 'idle',
        brainState: 'listening',
        isSleeping: false,
        connectionState: 'connected',
      }),
    ).toMatchObject({ active: true, micOpen: false, source: 'brain', detail: 'Lyra đang lắng nghe' });

    // Tắt mic chủ động hoặc đang ngủ -> đèn báo phải tắt tuyệt đối
    expect(
      deriveCupListeningIndicator({
        micMode: 'muted',
        brainState: 'listening',
        isSleeping: false,
        connectionState: 'connected',
      }).active,
    ).toBe(false);

    expect(
      deriveCupListeningIndicator({
        micMode: 'talking',
        brainState: 'listening',
        isSleeping: true,
        connectionState: 'reconnecting',
      }).active,
    ).toBe(false);

    expect(
      deriveCupListeningIndicator({
        micMode: 'idle',
        brainState: 'speaking',
        isSleeping: false,
        connectionState: 'connected',
      }).active,
    ).toBe(false);
  });

  it('buildCupInfoSnapshot định dạng IP, ghép đôi, phiên bản và lọc sạch token khỏi địa chỉ', () => {
    expect(sanitizeHostDisplay('http://user:pass@127.0.0.1:9444/cup.html?token=secret123#top')).toBe(
      '127.0.0.1:9444',
    );
    expect(sanitizeHostDisplay('192.168.1.30:9443?token=abc')).toBe('192.168.1.30:9443');
    expect(sanitizeHostDisplay('')).toBe('Không xác định');
    expect(formatShortFingerprint('abcdef1234567890fedcba')).toBe('abcdef12…dcba');
    expect(formatShortFingerprint('shortfp')).toBe('shortfp');
    expect(formatShortFingerprint(null)).toBeNull();

    const uiState = deriveCupUiState(
      'connected',
      {
        type: 'status',
        connection: 'connected',
        paired: true,
        server_host: '192.168.1.25',
        server_port: 9443,
        server_fp: 'a1b2c3d4e5f60718293a4b5c',
      },
      true,
    );

    const snapshot = buildCupInfoSnapshot({
      bridgeStatus: {
        type: 'status',
        connection: 'connected',
        paired: true,
        server_host: '192.168.1.25',
        server_port: 9443,
        server_fp: 'a1b2c3d4e5f60718293a4b5c',
      },
      uiState,
      cupHost: 'http://127.0.0.1:9444/cup.html?token=SUPER_SECRET',
    });

    expect(snapshot).toEqual({
      serverEndpoint: '192.168.1.25:9443',
      cupAddress: '127.0.0.1:9444',
      pairingLabel: 'Đã ghép đôi',
      paired: true,
      connectionLabel: 'Đã nối LIVA',
      serverFingerprintShort: 'a1b2c3d4…4b5c',
      appVersion: CUP_APP_VERSION,
      protocolVersion: CUP_PROTOCOL_VERSION,
    });
    expect(JSON.stringify(snapshot)).not.toContain('SUPER_SECRET');
  });

  it('CupInfoGestureDetector nhận vuốt xuống từ mép trên, vuốt lên để đóng và chạm 3 lần nhanh', () => {
    let fakeNow = 10_000;
    const detector = new CupInfoGestureDetector({ now: () => fakeNow });

    // Vuốt từ giữa màn (y=240 > topZonePx) không mở
    detector.beginSwipe({ x: 100, y: 240 });
    expect(detector.endSwipe({ x: 100, y: 360 }, false)).toBeNull();

    // Vuốt lệch ngang quá xa không mở
    detector.beginSwipe({ x: 40, y: 20 });
    expect(detector.endSwipe({ x: 220, y: 140 }, false)).toBeNull();

    // Vuốt xuống từ mép trên >= 64 px -> mở
    detector.beginSwipe({ x: 120, y: 24 });
    expect(detector.endSwipe({ x: 125, y: 24 + INFO_SWIPE_MIN_DISTANCE_PX }, false)).toBe('open');

    // Khi đang mở, vuốt lên >= 64 px -> đóng
    detector.beginSwipe({ x: 120, y: 200 });
    expect(detector.endSwipe({ x: 118, y: 200 - INFO_SWIPE_MIN_DISTANCE_PX }, true)).toBe('close');

    // Chạm 3 lần cách nhau quá xa -> không kích hoạt
    expect(detector.recordTopTap()).toBeNull();
    fakeNow += INFO_TRIPLE_TAP_WINDOW_MS + 100;
    expect(detector.recordTopTap()).toBeNull();
    fakeNow += 200;
    expect(detector.recordTopTap()).toBeNull();

    // Chạm nhanh đủ 3 lần trong cửa sổ -> toggle
    fakeNow += 200;
    expect(detector.recordTopTap()).toBe('toggle');

    // Phím tắt
    expect(
      resolveInfoShortcutAction({ code: 'KeyI', key: 'i', ctrlKey: false, metaKey: false, altKey: false, repeat: false }, false),
    ).toBe('toggle');
    expect(
      resolveInfoShortcutAction({ code: 'KeyI', key: 'i', ctrlKey: true, metaKey: false, altKey: false, repeat: false }, false),
    ).toBeNull();
    expect(
      resolveInfoShortcutAction({ code: 'F1', key: 'F1', ctrlKey: false, metaKey: false, altKey: false, repeat: false }, false),
    ).toBe('toggle');
    expect(
      resolveInfoShortcutAction({ code: 'Escape', key: 'Escape', ctrlKey: false, metaKey: false, altKey: false, repeat: false }, true),
    ).toBe('close');
    expect(
      resolveInfoShortcutAction({ code: 'Escape', key: 'Escape', ctrlKey: false, metaKey: false, altKey: false, repeat: false }, false),
    ).toBeNull();
  });
});

describe('CupApp.vue — D27 phần 3 (đèn đang nghe, tối màn theo PRESENCE, trang thông tin nhỏ)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetVisemes();
    setVisemeClock(null);
    setAvatarRimState('idle');
  });

  it('hiện đèn báo "Đang nghe" trên màn khi mở mic hoặc STATE=listening, và tắt ngay khi dừng/tắt mic/ngủ', async () => {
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
      transport.emitControl({
        type: 'status',
        connection: 'connected',
        paired: true,
        server_host: '192.168.1.25',
        server_port: 9443,
      });
      await nextTick();

      // Ban đầu nghỉ -> không hiện đèn đang nghe
      expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(false);
      expect(wrapper.get('[data-testid="cup-frame"]').classes()).not.toContain('cup-frame--listening');

      // Mở mic bằng nút nói -> bật đèn báo đang nghe + LED + viền sáng
      const talkBtn = wrapper.get('[data-testid="cup-talk-button"]');
      await talkBtn.trigger('pointerdown');
      vi.advanceTimersByTime(100);
      await talkBtn.trigger('pointerup');
      await nextTick();

      const indicator = wrapper.get('[data-testid="cup-listening-indicator"]');
      expect(indicator.attributes('data-listening')).toBe('true');
      expect(indicator.attributes('data-mic-open')).toBe('true');
      expect(indicator.attributes('data-source')).toBe('mic');
      expect(indicator.text()).toContain('Đang nghe');
      expect(indicator.text()).toContain('Mic đang mở');
      expect(wrapper.find('[data-testid="cup-listening-led"]').exists()).toBe(true);
      expect(wrapper.get('[data-testid="cup-frame"]').classes()).toContain('cup-frame--listening');

      // Bấm dừng nói -> tắt đèn ngay
      await talkBtn.trigger('pointerdown');
      vi.advanceTimersByTime(80);
      await talkBtn.trigger('pointerup');
      await nextTick();
      expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(false);

      // LIVA gửi STATE: listening -> bật đèn nguồn brain
      transport.emitEnvelope(1, { type: 'state', data: { state: 'listening', turn_epoch: 1 } });
      await nextTick();
      const brainInd = wrapper.get('[data-testid="cup-listening-indicator"]');
      expect(brainInd.attributes('data-source')).toBe('brain');
      expect(brainInd.attributes('data-mic-open')).toBe('false');

      // Giữ Space tắt mic (muted) -> đèn báo phải tắt ngay kể cả khi STATE đang là listening
      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Space' }));
      vi.advanceTimersByTime(HOLD_TO_MUTE_MS);
      window.dispatchEvent(new KeyboardEvent('keyup', { code: 'Space' }));
      await nextTick();
      expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(false);

      // Mở mic lại rồi mất kết nối (ngủ) -> tắt đèn báo ngay
      window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Space' }));
      vi.advanceTimersByTime(80);
      window.dispatchEvent(new KeyboardEvent('keyup', { code: 'Space' }));
      await nextTick();
      expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(true);

      transport.emitControl({ type: 'status', connection: 'reconnecting', paired: true, attempt: 1 });
      await nextTick();
      expect(wrapper.find('[data-testid="cup-listening-indicator"]').exists()).toBe(false);

      wrapper.unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it('tối dần màn hình khi PRESENCE vắng lâu và sáng lại khi có người quay lại hoặc chạm màn hình', async () => {
    vi.useFakeTimers();
    try {
      const transport = new MockCupTransport();
      const ft = makeMockFaceTracking();
      const wrapper = mount(CupApp, {
        props: {
          transport,
          faceTracking: ft.api,
          awayDimStartMs: 5_000,
          awayDeepDimMs: 12_000,
        },
        global: { stubs: { VRMEngine: VRMEngineStub } },
      });

      await Promise.resolve();
      await Promise.resolve();
      transport.emitControl({ type: 'status', connection: 'connected', paired: true });
      await nextTick();

      // Bật camera hiện diện -> phát hiện mặt (500 ms -> present)
      await wrapper.get('[data-testid="cup-presence-toggle"]').trigger('click');
      await Promise.resolve();
      ft.faceData.value = { ...defaultFaceData(), isDetected: true, confidence: 0.92 };
      await nextTick();
      vi.advanceTimersByTime(PRESENCE_ENTER_DEBOUNCE_MS);
      await nextTick();

      const frame = wrapper.get('[data-testid="cup-frame"]');
      expect(frame.attributes('data-dim-level')).toBe('bright');
      expect(wrapper.find('[data-testid="cup-presence-dim-overlay"]').exists()).toBe(false);

      // Người rời đi -> sau 15 000 ms phát `away`, chưa tối ngay
      ft.faceData.value = { ...defaultFaceData(), isDetected: false, confidence: 0 };
      await nextTick();
      vi.advanceTimersByTime(PRESENCE_AWAY_DEBOUNCE_MS);
      await nextTick();
      expect(frame.attributes('data-dim-level')).toBe('bright');

      // Sau thêm 5 000 ms -> nấc 1 `dimming`
      vi.advanceTimersByTime(5_000);
      await nextTick();
      expect(frame.attributes('data-dim-level')).toBe('dimming');
      expect(frame.classes()).toContain('cup-frame--presence-dimming');
      expect(wrapper.get('[data-testid="cup-presence-dim-overlay"]').attributes('data-dim-level')).toBe('dimming');

      // Sau thêm 7 000 ms (tổng 12 000 ms vắng) -> nấc 2 `dimmed`
      vi.advanceTimersByTime(7_000);
      await nextTick();
      expect(frame.attributes('data-dim-level')).toBe('dimmed');
      expect(frame.classes()).toContain('cup-frame--presence-dimmed');
      expect(wrapper.get('[data-testid="cup-presence-dim-overlay"]').text()).toContain('Vắng người');

      // Chạm vào khung màn hình -> sáng lại ngay lập tức
      dispatchPointer(frame.element, 'pointerdown', 150, 300);
      dispatchPointer(frame.element, 'pointerup', 150, 300);
      await nextTick();
      expect(frame.attributes('data-dim-level')).toBe('bright');
      expect(wrapper.find('[data-testid="cup-presence-dim-overlay"]').exists()).toBe(false);

      // Để tối lại lần nữa rồi người quay lại (`present` 500 ms) -> tự sáng lại
      vi.advanceTimersByTime(12_000);
      await nextTick();
      expect(frame.attributes('data-dim-level')).toBe('dimmed');

      ft.faceData.value = { ...defaultFaceData(), isDetected: true, confidence: 0.95 };
      await nextTick();
      vi.advanceTimersByTime(PRESENCE_ENTER_DEBOUNCE_MS);
      await nextTick();
      expect(frame.attributes('data-dim-level')).toBe('bright');
      expect(wrapper.find('[data-testid="cup-presence-dim-overlay"]').exists()).toBe(false);

      wrapper.unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it('mở/đóng trang thông tin nhỏ (IP, ghép đôi, phiên bản) bằng phím I/F1/Esc và cử chỉ vuốt/chạm 3 lần', async () => {
    const transport = new MockCupTransport();
    const ft = makeMockFaceTracking();
    const wrapper = mount(CupApp, {
      props: {
        transport,
        faceTracking: ft.api,
        appVersion: '1.0.0-cup',
      },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });

    await Promise.resolve();
    await Promise.resolve();
    transport.emitControl({
      type: 'status',
      connection: 'connected',
      paired: true,
      server_host: '192.168.1.42',
      server_port: 9443,
      server_fp: 'deadbeef1122334455667788',
    });
    await nextTick();

    // Mặc định ẩn
    expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(false);

    // 1. Nhấn phím I -> mở bảng thông tin hiển thị đủ IP, ghép đôi, phiên bản
    window.dispatchEvent(new KeyboardEvent('keydown', { code: 'KeyI', key: 'i' }));
    await nextTick();
    expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(true);
    expect(wrapper.get('[data-testid="cup-info-server-ip"]').text()).toBe('192.168.1.42:9443');
    expect(wrapper.get('[data-testid="cup-info-pairing"]').text()).toContain('Đã ghép đôi');
    expect(wrapper.get('[data-testid="cup-info-connection"]').text()).toContain('Đã nối LIVA');
    expect(wrapper.get('[data-testid="cup-info-fingerprint"]').text()).toBe('deadbeef…7788');
    expect(wrapper.get('[data-testid="cup-info-version"]').text()).toContain('v1.0.0-cup');
    expect(wrapper.get('[data-testid="cup-info-version"]').text()).toContain(CUP_PROTOCOL_VERSION);

    // Nhấn Escape -> đóng
    window.dispatchEvent(new KeyboardEvent('keydown', { code: 'Escape', key: 'Escape' }));
    await nextTick();
    expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(false);

    // 2. Vuốt xuống từ mép trên -> mở; vuốt lên -> đóng
    const frame = wrapper.get('[data-testid="cup-frame"]');
    dispatchPointer(frame.element, 'pointerdown', 120, 20);
    dispatchPointer(frame.element, 'pointerup', 122, 140);
    await nextTick();
    expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(true);

    dispatchPointer(frame.element, 'pointerdown', 120, 220);
    dispatchPointer(frame.element, 'pointerup', 120, 100);
    await nextTick();
    expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(false);

    // 3. Chạm 3 lần vào thanh trạng thái trên cùng -> mở; bấm nút đóng ✕ -> đóng
    const statusBar = wrapper.get('[data-testid="cup-status-bar"]');
    await statusBar.trigger('click');
    await statusBar.trigger('click');
    await statusBar.trigger('click');
    await nextTick();
    expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(true);

    await wrapper.get('[data-testid="cup-info-close"]').trigger('click');
    await nextTick();
    expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(false);

    // 3b. Nhấn F1 -> mở; bấm nền backdrop -> đóng
    window.dispatchEvent(new KeyboardEvent('keydown', { code: 'F1', key: 'F1' }));
    await nextTick();
    expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(true);
    await wrapper.get('[data-testid="cup-info-overlay"]').trigger('click');
    await nextTick();
    expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(false);

    // 4. Bỏ qua phím I khi đang gõ trong ô nhập liệu
    const input = document.createElement('input');
    document.body.appendChild(input);
    try {
      const evt = new KeyboardEvent('keydown', { code: 'KeyI', key: 'i', bubbles: true });
      input.dispatchEvent(evt);
      await nextTick();
      expect(wrapper.find('[data-testid="cup-info-overlay"]').exists()).toBe(false);
    } finally {
      input.remove();
    }

    wrapper.unmount();
  });
});
