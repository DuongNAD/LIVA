/**
 * K27 (BL-02): Kiểm tra hiển thị thông báo hẹn giờ/báo thức trên WidgetApp và màn hình Cốc (CupApp).
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { defineComponent, h, nextTick, ref } from 'vue';
import { MockCupTransport } from '../../src/cup/CupTransport';

const tauri = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
  unlisteners: new Map<string, ReturnType<typeof vi.fn>>(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: tauri.invoke,
  Channel: class {
    onmessage: ((message: unknown) => void) | null = null;
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: tauri.listen,
}));

vi.mock('url', async (importOriginal) => {
  const original = await importOriginal<typeof import('url')>();
  return { ...original, fileURLToPath: () => 'C:\\dummy' };
});

vi.mock('../../src/composables/useGateway', () => ({
  useGateway: () => ({
    userProfile: ref({ name: 'User', language: 'vi-VN' }),
    isConnected: ref(true),
    systemStatus: ref({}),
    configData: ref({}),
    sendMsg: vi.fn(),
    cancelLlm: vi.fn(),
    emergencyStopCua: vi.fn(),
    init: vi.fn(),
    saveUserProfile: vi.fn(),
    registerCallback: vi.fn(),
    unregisterCallback: vi.fn(),
  }),
}));

vi.mock('../../src/composables/useI18n', () => ({
  useI18n: () => ({ t: (key: string) => key, currentLang: ref('vi-VN') }),
}));

vi.mock('../../src/composables/useVoicePipeline', () => ({
  useVoicePipeline: () => ({
    startPipeline: vi.fn().mockResolvedValue(undefined),
    stopPipeline: vi.fn().mockResolvedValue(undefined),
    interrupt: vi.fn().mockResolvedValue(undefined),
    setPassive: vi.fn(),
    setProcessing: vi.fn(),
    keepAlive: vi.fn(),
    setLanguage: vi.fn(),
    setTtsVoice: vi.fn(),
    setWakeWordThreshold: vi.fn(),
    toggleVoice: vi.fn(),
    onWakeWordDetected: vi.fn(),
    muteWakeWord: vi.fn(),
    unmuteWakeWord: vi.fn(),
    muteWakeWordFor: vi.fn(),
    activateWebSpeechFallback: vi.fn(),
    deactivateWebSpeechFallback: vi.fn(),
    setVoiceRoute: vi.fn().mockResolvedValue(undefined),
    state: ref('OFF'),
    isReady: ref(true),
    pipelineState: ref('IDLE'),
    isSpeaking: ref(false),
    transcript: ref(''),
    aiResponse: ref(''),
    audioLevel: ref(0),
    volumeLevel: ref(0),
    wakeWordThreshold: ref(0.5),
    wakeProbeFeedback: ref({ outcome: 'idle', score: null, transcript: '' }),
    diagnosticsPanelRef: ref(null),
    isSupported: ref(true),
    pipelineError: ref(''),
    pipelineErrorKind: ref('none'),
    voiceRoute: ref<'desktop' | 'cup'>('desktop'),
    cupRouteDeviceId: ref<string | null>(null),
  }),
}));

vi.mock('../../src/composables/useSpeakerPlayback', () => ({
  useSpeakerPlayback: () => ({
    stop: vi.fn(),
    flush: vi.fn(),
    close: vi.fn(),
    unblock: vi.fn(),
    isBlocked: vi.fn(() => false),
    isPlaying: vi.fn(() => false),
    hasActiveSources: vi.fn(() => false),
    setMasterVolume: vi.fn(),
    enqueueSpeakerPayload: vi.fn(),
    enqueueEncodedAudio: vi.fn().mockResolvedValue(undefined),
    getContext: vi.fn(() => ({ currentTime: 0 })),
    getAnalyser: vi.fn(() => null),
  }),
}));

vi.mock('../../src/composables/use3DModel', () => ({
  use3DModel: () => ({
    vrm: ref(null),
    currentModelFormat: ref(null),
    loadModel: vi.fn(),
    initRenderer: vi.fn(),
    startRenderLoop: vi.fn(),
    stopRenderLoop: vi.fn(),
    dispose: vi.fn(),
    updateLookAt: vi.fn(),
    updateExpressions: vi.fn(),
    setThinking: vi.fn(),
  }),
}));

vi.mock('../../src/composables/useFaceTracking', () => ({
  useFaceTracking: () => ({
    isActive: ref(false),
    startTracking: vi.fn(),
    stopTracking: vi.fn(),
    expressions: ref({}),
    lookAt: ref({ x: 0, y: 0, z: 0 }),
  }),
}));

const VRMEngineStub = defineComponent({
  name: 'VRMEngine',
  setup(_, { expose }) {
    expose({
      setExpression: vi.fn(),
      playGesture: vi.fn(),
      moveTo: vi.fn(),
      inspectScreenPoint: vi.fn(),
      clearInspection: vi.fn(),
      jump: vi.fn(),
      stopMoving: vi.fn(),
      setWander: vi.fn(),
      setThinking: vi.fn(),
      startAudioLipSync: vi.fn(),
      stopAudioLipSync: vi.fn(),
      onBargeIn: vi.fn(),
      setVisemeTimeline: vi.fn(),
      scheduleChunk: vi.fn(),
      syncClock: vi.fn(),
      flush: vi.fn(),
    });
    return () => h('div', { 'data-testid': 'vrm-stub' });
  },
});

import WidgetApp from '../../src/WidgetApp.vue';
import CupApp from '../../src/cup/CupApp.vue';
import { TauriAdapter } from '../../src/platform/TauriAdapter';

class TestTauriAdapter extends TauriAdapter {
  async invokeBackend(command: string, args?: Record<string, unknown>) {
    return tauri.invoke(command, args);
  }
}

describe('K27 UI — thông báo hẹn giờ trên WidgetApp và màn hình Cốc CupApp', () => {
  let wrapper: VueWrapper | null = null;

  beforeEach(() => {
    vi.clearAllMocks();
    tauri.listeners.clear();
    tauri.unlisteners.clear();
    tauri.invoke.mockResolvedValue({ status: 'ok' });
    tauri.listen.mockImplementation(
      async (eventName: string, handler: (event: { payload: unknown }) => void) => {
        tauri.listeners.set(eventName, handler);
        const unlisten = vi.fn();
        tauri.unlisteners.set(eventName, unlisten);
        return unlisten;
      },
    );
  });

  afterEach(() => {
    wrapper?.unmount();
    wrapper = null;
  });

  it('WidgetApp hiển thị biểu ngữ thông báo khi nhận Tauri event timer:fired và đóng được', async () => {
    wrapper = mount(WidgetApp, {
      global: {
        provide: { platform: new TestTauriAdapter() },
        stubs: {
          VRMEngine: VRMEngineStub,
          Live2DEngine: VRMEngineStub,
          ToolPanel: true,
          ResourceMeter: true,
        },
      },
    });
    await flushPromises();
    await vi.waitFor(() => expect(tauri.listeners.has('timer:fired')).toBe(true));

    expect(wrapper.find('[data-testid="timer-fired-banner"]').exists()).toBe(false);
    const handler = tauri.listeners.get('timer:fired');
    expect(handler).toBeDefined();

    handler!({
      payload: {
        id: 't_widget_1',
        kind: 'alarm',
        label: 'Họp nhóm',
        fire_at_ms: 1_760_000_000_000,
        fired_at_ms: 1_760_000_000_050,
        cup_connected: true,
        cup_device_id: 'cup-1',
      },
    });
    await nextTick();

    const banner = wrapper.find('[data-testid="timer-fired-banner"]');
    expect(banner.exists()).toBe(true);
    expect(banner.text()).toContain('wg_alarm_fired_title');
    expect(banner.text()).toContain('Họp nhóm');
    expect(banner.text()).toContain('wg_timer_cup_synced');

    await wrapper.find('[data-testid="timer-fired-dismiss"]').trigger('click');
    await nextTick();
    expect(wrapper.find('[data-testid="timer-fired-banner"]').exists()).toBe(false);
  });

  it('CupApp hiển thị đếm ngược và cảnh báo hết giờ từ khung STATE.detail có sẵn', async () => {
    const transport = new MockCupTransport();
    wrapper = mount(CupApp, {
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

    expect(wrapper.find('[data-testid="cup-timer-overlay"]').exists()).toBe(false);

    // 1. Đếm ngược qua STATE.detail
    transport.emitEnvelope(1, {
      type: 'state',
      data: {
        state: 'idle',
        turn_epoch: 1,
        detail: 'timer_countdown:cup_t1|65000|Pha trà',
      },
    });
    await nextTick();

    const countdown = wrapper.find('[data-testid="cup-timer-overlay"]');
    expect(countdown.exists()).toBe(true);
    expect(countdown.attributes('data-timer-mode')).toBe('countdown');
    expect(wrapper.find('[data-testid="cup-timer-clock"]').text()).toBe('01:05');
    expect(countdown.text()).toContain('Pha trà');

    // 2. Hết giờ qua STATE.detail
    transport.emitEnvelope(2, {
      type: 'state',
      data: {
        state: 'idle',
        turn_epoch: 2,
        detail: 'timer_fired:cup_t1|timer|Pha trà',
      },
    });
    await nextTick();

    const fired = wrapper.find('[data-testid="cup-timer-overlay"]');
    expect(fired.exists()).toBe(true);
    expect(fired.attributes('data-timer-mode')).toBe('fired');
    expect(fired.text()).toContain('Hết giờ');
    expect(fired.text()).toContain('Pha trà');

    // 3. Xoá lớp phủ qua `timer_clear`
    transport.emitEnvelope(3, {
      type: 'state',
      data: {
        state: 'idle',
        turn_epoch: 3,
        detail: 'timer_clear',
      },
    });
    await nextTick();
    expect(wrapper.find('[data-testid="cup-timer-overlay"]').exists()).toBe(false);
  });
});
