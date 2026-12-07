/**
 * K31 (STOP-BUTTONS — BL-10, BL-11, BL-12):
 *  1. BL-10: Nút dừng trên widget gửi `llm:cancel` (payload `{}`) khi Lyra đang nghĩ hoặc đang stream chữ,
 *     và giữ nút dừng hiển thị suốt pha stream (không biến mất ngay khi nhận `ai_stream_start`).
 *  2. BL-11: Nút dừng khẩn điều khiển máy tính (`[data-testid="cua-emergency-stop-btn"]`) gửi
 *     `cua:emergency_stop` với payload `{}` (tuyệt đối không có `reset: true`), cập nhật trạng thái
 *     halted và hiển thị thông báo phản hồi / lỗi.
 *  3. BL-12: Ẩn hai nút chết "Memory Knot" và "Shadow Digest" khỏi widget cho tới khi có tính năng thật.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { defineComponent, h, nextTick, ref } from 'vue';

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

const voiceMock = vi.hoisted(() => ({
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
}));

vi.mock('../../src/composables/useVoicePipeline', () => ({
  useVoicePipeline: () => ({
    ...voiceMock,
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

const speakerMock = vi.hoisted(() => ({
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
}));

vi.mock('../../src/composables/useSpeakerPlayback', () => ({
  useSpeakerPlayback: () => speakerMock,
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

const AvatarEngineStub = defineComponent({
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
      onBargeIn: vi.fn(),
      triggerMotion: vi.fn(),
      getScreenBounds: vi.fn(() => null),
      setVisemeTimeline: vi.fn(),
      flush: vi.fn(),
    });
    return () => h('div', { 'data-testid': 'avatar-engine' });
  },
});

import WidgetApp from '../../src/WidgetApp.vue';
import { TauriAdapter } from '../../src/platform/TauriAdapter';

class TestTauriAdapter extends TauriAdapter {
  async invokeBackend(command: string, args?: Record<string, unknown>) {
    return tauri.invoke(command, args);
  }
}

interface StreamCall {
  command: string;
  reqId: string;
  payload: unknown;
  resolve: (value: unknown) => void;
  reject: (reason: unknown) => void;
}

let ipcResults: Record<string, unknown>;
let streamCalls: StreamCall[];
let wrapper: VueWrapper | null = null;

const nativeCallArgs = (command: string) =>
  tauri.invoke.mock.calls
    .filter(([cmd, args]) => cmd === 'native_ipc_call' && (args as { command: string }).command === command)
    .map(([, args]) => (args as { payload: unknown }).payload);

const emitChunk = (reqId: string, textChunk: string) => {
  const handler = tauri.listeners.get(`ipc-stream:${reqId}`);
  if (!handler) throw new Error(`no listener for ipc-stream:${reqId}`);
  handler({
    payload: {
      id: reqId,
      status: 'ok',
      data: { token: textChunk, textChunk, done: false, isThought: false },
    },
  });
};

const mountTauriWidget = async () => {
  wrapper = mount(WidgetApp, {
    global: {
      provide: { platform: new TestTauriAdapter() },
      stubs: { VRMEngine: AvatarEngineStub, ResourceMeter: true },
    },
  });
  await flushPromises();
  await nextTick();
  // Mở thanh chat để thấy nút gửi / nút dừng
  const collapseBtn = wrapper.find('.collapsed-pill, button[title="wg_collapse"]');
  if (collapseBtn.exists()) {
    await collapseBtn.trigger('click');
    await nextTick();
  }
  return wrapper;
};

describe('K31 STOP-BUTTONS (BL-10, BL-11, BL-12)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    tauri.listeners.clear();
    tauri.unlisteners.clear();
    streamCalls = [];
    ipcResults = {
      get_config: {},
      get_avatar_models: { models: [] },
      get_user_profile: { name: 'User', language: 'vi-VN' },
      'message:pending': { drafts: [] },
      'llm:cancel': { success: true, cancelled: true, status: 'cancellation_requested' },
      'cua:emergency_stop': { halted: true, latency_ms: 1 },
    };

    tauri.listen.mockImplementation(async (eventName: string, handler: (ev: { payload: unknown }) => void) => {
      tauri.listeners.set(eventName, handler);
      const unlisten = vi.fn(() => {
        tauri.listeners.delete(eventName);
      });
      tauri.unlisteners.set(eventName, unlisten);
      return unlisten;
    });

    tauri.invoke.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'voice_subscribe' || cmd === 'voice_interrupt') {
        return Promise.resolve(null);
      }
      if (cmd === 'native_ipc_call_stream') {
        return new Promise((resolve, reject) => {
          streamCalls.push({
            command: String(args?.command ?? ''),
            reqId: String(args?.reqId ?? ''),
            payload: args?.payload,
            resolve,
            reject,
          });
        });
      }
      if (cmd === 'native_ipc_call') {
        const command = String(args?.command ?? '');
        const outcome = ipcResults[command];
        if (outcome instanceof Error) {
          return Promise.reject(outcome.message);
        }
        return Promise.resolve(outcome ?? {});
      }
      return Promise.resolve(null);
    });
  });

  afterEach(() => {
    wrapper?.unmount();
    wrapper = null;
  });

  it('BL-10: bấm nút dừng trong pha đang nghĩ (ai_thinking_start) gọi llm:cancel với payload {}', async () => {
    const w = await mountTauriWidget();

    const input = w.get('input.chat-input');
    await input.setValue('Hãy viết một bài văn rất dài');
    await input.trigger('keyup.enter');
    await flushPromises();
    await nextTick();

    expect(streamCalls).toHaveLength(1);
    expect(streamCalls[0].command).toBe('chat:completion');

    const stopBtn = w.get('[data-testid="desktop-mic-btn"]');
    expect(stopBtn.attributes('title')).toBe('wg_interrupt');

    await stopBtn.trigger('click');
    await flushPromises();

    expect(speakerMock.stop).toHaveBeenCalled();
    expect(voiceMock.interrupt).toHaveBeenCalled();
    expect(tauri.invoke).toHaveBeenCalledWith('voice_interrupt', { epoch_id: 0 });
    expect(nativeCallArgs('llm:cancel')).toEqual([{}]);
  });

  it('BL-10: nút dừng vẫn hiện sau khi mảnh chữ đầu (ai_stream_start) tới và gọi llm:cancel khi bấm', async () => {
    const w = await mountTauriWidget();

    const input = w.get('input.chat-input');
    await input.setValue('Giải thích dài về lịch sử toán học');
    await input.trigger('keyup.enter');
    await flushPromises();
    await nextTick();

    const { reqId, resolve } = streamCalls[0];
    // Nhận token đầu tiên -> kích ai_stream_start (lỗi cũ làm isThinking=false và ẩn mất nút dừng!)
    emitChunk(reqId, 'Đoạn một đang chảy...');
    await flushPromises();
    await nextTick();

    const stopBtn = w.get('[data-testid="desktop-mic-btn"]');
    expect(stopBtn.attributes('title')).toBe('wg_interrupt');

    await stopBtn.trigger('click');
    await flushPromises();

    expect(nativeCallArgs('llm:cancel')).toEqual([{}]);

    // Khi lõi kết thúc lượt sớm với phần chữ đã sinh, nút trở về trạng thái micro thường
    resolve({ text: 'Đoạn một đang chảy...', done: true });
    await flushPromises();
    await nextTick();

    expect(w.get('[data-testid="desktop-mic-btn"]').attributes('title')).toBe('wg_start_mic');
  });

  it('BL-11: nút dừng khẩn điều khiển máy tính gọi cua:emergency_stop với {} (không reset), cập nhật trạng thái và báo lỗi khi thất bại', async () => {
    const w = await mountTauriWidget();

    const emergencyBtn = w.get('[data-testid="cua-emergency-stop-btn"]');
    expect(emergencyBtn.attributes('title')).toBe('wg_cua_emergency_stop');

    await emergencyBtn.trigger('click');
    await flushPromises();
    await nextTick();

    const calls = nativeCallArgs('cua:emergency_stop');
    expect(calls).toEqual([{}]);
    expect((calls[0] as Record<string, unknown>).reset).toBeUndefined();
    expect(emergencyBtn.attributes('title')).toBe('wg_cua_halted_title');
    expect(w.text()).toContain('wg_cua_stopped');

    // Khi IPC trả lỗi -> vẫn hiện thông báo lỗi rõ ràng, không văng exception
    ipcResults['cua:emergency_stop'] = new Error('CUA offline');
    await emergencyBtn.trigger('click');
    await flushPromises();
    await nextTick();

    expect(w.text()).toContain('CUA offline');
  });

  it('BL-12: ẩn hai nút chết Memory Knot và Shadow Digest trên widget, giữ nút Cuộc trò chuyện mới và dừng khẩn CUA', async () => {
    const w = await mountTauriWidget();

    expect(w.find('button[title="Memory Knot"]').exists()).toBe(false);
    expect(w.find('button[title="Shadow Digest"]').exists()).toBe(false);
    expect(w.find('button[title="wg_new_chat"]').exists()).toBe(true);
    expect(w.find('[data-testid="cua-emergency-stop-btn"]').exists()).toBe(true);
  });
});
