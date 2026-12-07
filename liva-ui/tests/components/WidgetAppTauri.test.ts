/**
 * Widget trong Tauri (N8 của `docs/04-ke-hoach/01-lo-trinh.md`).
 *
 * `WidgetApp.test.ts` bơm sự kiện qua `MockWebSocket`, tức đường trình duyệt —
 * đường mà bản Tauri không bao giờ đi. Từ `f041c087` lõi không còn gateway
 * WebSocket, nên một bộ test chỉ có đường đó xanh trong khi bong bóng chat của
 * bản Tauri không hiện chữ nào.
 *
 * File này mount `WidgetApp.vue` với `TauriAdapter` (xem `TestTauriAdapter`)
 * và chỉ mock biên `@tauri-apps/api` (`invoke`, `listen`, `Channel`): mảnh trả lời được phát
 * trên `ipc-stream:<reqId>` đúng hình `IpcTokenChunkRef` mà lõi tuần tự hoá,
 * và giá trị trả về của `native_ipc_call_stream` là `{ text, done, usage }`
 * như `handle_chat_completion_scoped`.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { defineComponent, h, nextTick, ref } from 'vue';

type StreamHandler = (event: { payload: unknown }) => void;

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
    init: vi.fn(),
    saveUserProfile: vi.fn(),
    registerCallback: vi.fn(),
    unregisterCallback: vi.fn(),
  }),
}));

vi.mock('../../src/composables/useI18n', () => ({
  useI18n: () => ({ t: (key: string) => key, currentLang: ref('vi-VN') }),
}));

const voiceRouteState = vi.hoisted(() => ({
  voiceRoute: null as null | ReturnType<typeof ref<'desktop' | 'cup'>>,
  cupRouteDeviceId: null as null | ReturnType<typeof ref<string | null>>,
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
  setVoiceRoute: vi.fn(async (route: 'desktop' | 'cup', deviceId: string | null = null) => {
    if (voiceRouteState.voiceRoute) voiceRouteState.voiceRoute.value = route;
    if (voiceRouteState.cupRouteDeviceId) {
      voiceRouteState.cupRouteDeviceId.value = route === 'cup' ? deviceId : null;
    }
  }),
}));

vi.mock('../../src/composables/useVoicePipeline', () => ({
  useVoicePipeline: () => {
    const voiceRoute = ref<'desktop' | 'cup'>('desktop');
    const cupRouteDeviceId = ref<string | null>(null);
    voiceRouteState.voiceRoute = voiceRoute;
    voiceRouteState.cupRouteDeviceId = cupRouteDeviceId;
    return {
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
      voiceRoute,
      cupRouteDeviceId,
    };
  },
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
  lastOptions: null as {
    onChunkEnded?: (meta: { turnEpoch: number; seqId: number }) => void;
  } | null,
}));

vi.mock('../../src/composables/useSpeakerPlayback', () => ({
  useSpeakerPlayback: (options?: { onChunkEnded?: (meta: { turnEpoch: number; seqId: number }) => void }) => {
    speakerMock.lastOptions = options ?? null;
    return speakerMock;
  },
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

const avatarEngineMock = {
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
};

const AvatarEngineStub = defineComponent({
  name: 'VRMEngine',
  setup(_, { expose }) {
    expose(avatarEngineMock);
    return () => h('div', { 'data-testid': 'avatar-engine' });
  },
});

import WidgetApp from '../../src/WidgetApp.vue';
import { TauriAdapter } from '../../src/platform/TauriAdapter';

/**
 * `TauriAdapter` thật, trừ một chỗ: `invokeBackend` gốc làm
 * `await import('@tauri-apps/api/core')` mỗi lần gọi, và dưới Vitest 4.1 khi
 * nhiều lần import động như thế cùng đang chờ thì chỉ lần đầu nhận module đã
 * mock, các lần sau nhận module thật (đo 30/11/2026: `voice_subscribe` và ba
 * lệnh nạp dữ liệu của widget không bao giờ tới `invoke` mock). Đây là tật của
 * bộ chạy test, không phải của app — Vite đóng gói một module duy nhất — nên
 * ở đây gọi thẳng `invoke` đã mock, giữ nguyên ngữ nghĩa trả/ném của bản gốc.
 */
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

/** Kết quả `native_ipc_call` theo tên lệnh lõi; `Error` thì `invoke` bị từ chối bằng chuỗi lỗi như Rust. */
let ipcResults: Record<string, unknown>;
let streamCalls: StreamCall[];
let voiceChannel: { onmessage: ((msg: unknown) => void) | null } | null = null;
let wrapper: VueWrapper | null = null;

const nativeCommands = () =>
  tauri.invoke.mock.calls
    .filter(([cmd]) => cmd === 'native_ipc_call')
    .map(([, args]) => (args as { command: string }).command);

const nativeCallArgs = (command: string) =>
  tauri.invoke.mock.calls
    .filter(([cmd, args]) => cmd === 'native_ipc_call' && (args as { command: string }).command === command)
    .map(([, args]) => (args as { payload: unknown }).payload);

/** Phát một mảnh lên `ipc-stream:<reqId>` như task chuyển tiếp của vỏ Tauri. */
const emitChunk = (
  reqId: string,
  textChunk: string,
  extra: { done?: boolean; isThought?: boolean } = {}
) => {
  const handler = tauri.listeners.get(`ipc-stream:${reqId}`);
  if (!handler) throw new Error(`no listener for ipc-stream:${reqId}`);
  handler({
    payload: {
      id: reqId,
      status: 'ok',
      data: { token: textChunk, textChunk, done: false, isThought: false, ...extra },
    },
  });
};

/** Chữ của bong bóng trợ lý cuối cùng (bỏ qua chấm "đang nghĩ" cũng mang lớp `chat-bubble-ai`). */
const lastAssistantBubble = (w: VueWrapper) =>
  w
    .findAll('.chat-bubble-ai')
    .filter((bubble) => !bubble.find('.thinking-dot').exists())
    .at(-1)
    ?.text() ?? '';

async function mountTauriWidget() {
  wrapper = mount(WidgetApp, {
    global: {
      provide: { platform: new TestTauriAdapter() },
      stubs: {
        Live2DEngine: true,
        VRMEngine: AvatarEngineStub,
        VisionSensor: true,
        ResourceMeter: true,
      },
    },
  });
  // `voice_subscribe` xong thì transport gọi `onConnected`, và widget nạp dữ liệu.
  await vi.waitFor(() => expect(nativeCommands()).toContain('message:pending'));
  const vm = wrapper.vm as unknown as {
    isCollapsed: boolean;
    isThinking: boolean;
    engineMode: string;
    pendingDraft: { draft_id: string } | null;
    draftBusy: boolean;
    messages: { role: string; text: string; thinking?: string }[];
  };
  vm.isCollapsed = false;
  await nextTick();
  return { w: wrapper, vm };
}

async function typeAndSend(w: VueWrapper, text: string) {
  const input = w.get('input[type="text"]');
  await input.setValue(text);
  await input.trigger('keyup.enter');
  await vi.waitFor(() => expect(streamCalls).toHaveLength(1));
  return streamCalls[0];
}

describe('WidgetApp.vue trong Tauri (không MockWebSocket)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    ipcResults = {
      get_config: {},
      get_avatar_models: { models3d: [], models2d: [] },
      get_user_profile: { name: 'User', language: 'vi-VN' },
      'message:pending': { drafts: [] },
    };
    streamCalls = [];
    voiceChannel = null;
    tauri.listeners.clear();
    tauri.unlisteners.clear();

    tauri.invoke.mockImplementation((cmd: string, args: Record<string, unknown> = {}) => {
      if (cmd === 'voice_subscribe' && args.channel) {
        voiceChannel = args.channel as { onmessage: ((msg: unknown) => void) | null };
        return Promise.resolve(null);
      }
      if (cmd === 'native_ipc_call') {
        const result = ipcResults[args.command as string];
        if (result instanceof Error) return Promise.reject(result.message);
        return Promise.resolve(result ?? {});
      }
      if (cmd === 'native_ipc_call_stream') {
        return new Promise((resolve, reject) => {
          streamCalls.push({
            command: args.command as string,
            reqId: args.reqId as string,
            payload: args.payload,
            resolve,
            reject,
          });
        });
      }
      return Promise.resolve(null);
    });

    tauri.listen.mockImplementation(async (name: string, handler: StreamHandler) => {
      tauri.listeners.set(name, handler);
      const off = vi.fn(() => {
        tauri.listeners.delete(name);
      });
      tauri.unlisteners.set(name, off);
      return off;
    });
  });

  afterEach(() => {
    wrapper?.unmount();
    wrapper = null;
    voiceChannel = null;
    // `createVoiceChannel` gắn một `__TAURI_INTERNALS__` giả khi thiếu.
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it('gõ chữ: chat:completion đi qua native_ipc_call_stream và câu trả lời tới bong bóng chat', async () => {
    const { w, vm } = await mountTauriWidget();
    const call = await typeAndSend(w, 'Xin chào');

    // Payload thật của lõi: mảng `messages` kiểu OpenAI, không phải `{ text, session_id }`.
    expect(call.command).toBe('chat:completion');
    expect(call.payload).toEqual({
      messages: [{ role: 'user', content: 'Xin chào' }],
      stream: true,
    });
    expect(nativeCommands()).not.toContain('chat:completion');

    // Nghe `ipc-stream:<reqId>` TRƯỚC khi gọi lệnh, nếu không mảnh đầu có thể mất.
    const streamEvent = `ipc-stream:${call.reqId}`;
    const listenIdx = tauri.listen.mock.calls.findIndex(([name]) => name === streamEvent);
    const invokeIdx = tauri.invoke.mock.calls.findIndex(([cmd]) => cmd === 'native_ipc_call_stream');
    expect(listenIdx).toBeGreaterThanOrEqual(0);
    expect(tauri.listen.mock.invocationCallOrder[listenIdx]).toBeLessThan(
      tauri.invoke.mock.invocationCallOrder[invokeIdx]
    );
    expect(vm.isThinking).toBe(true);

    emitChunk(call.reqId, 'người dùng chào', { isThought: true });
    emitChunk(call.reqId, '[happy]Chào ');
    emitChunk(call.reqId, 'bạn!');

    // Bong bóng hiện chữ ngay trong lúc stream, thẻ cảm xúc được tách và áp lên avatar.
    await vi.waitFor(() => expect(lastAssistantBubble(w)).toContain('Chào bạn!'));
    expect(lastAssistantBubble(w)).not.toContain('[happy]');
    expect(avatarEngineMock.setExpression).toHaveBeenCalledWith('happy');
    expect(vm.messages.at(-1)?.thinking).toContain('người dùng chào');
    expect(vm.isThinking).toBe(false);

    const lateHandler = tauri.listeners.get(streamEvent);
    emitChunk(call.reqId, '', { done: true });
    call.resolve({
      text: '[happy]Chào bạn! Mình là Lyra.',
      done: true,
      usage: { prompt_tokens: 12, completion_tokens: 7, total_tokens: 19 },
    });

    // Giá trị trả về của `invoke` là câu trả lời cuối.
    await vi.waitFor(() => expect(lastAssistantBubble(w)).toContain('Chào bạn! Mình là Lyra.'));
    expect(lastAssistantBubble(w)).not.toContain('[happy]');
    expect(tauri.unlisteners.get(streamEvent)).toHaveBeenCalledTimes(1);

    // Vỏ chuyển mảnh bằng task riêng nên mảnh có thể tới sau `invoke`: phải bị bỏ.
    lateHandler?.({
      payload: { id: call.reqId, status: 'ok', data: { textChunk: ' TRÙNG', token: ' TRÙNG' } },
    });
    await nextTick();
    expect(lastAssistantBubble(w)).not.toContain('TRÙNG');

    // Xong lượt: hết "đang nghĩ", và widget hỏi lõi xem lượt vừa rồi có soạn bản nháp không.
    expect(vm.isThinking).toBe(false);
    await vi.waitFor(() =>
      expect(nativeCommands().filter((c) => c === 'message:pending')).toHaveLength(2)
    );
  });

  it('lõi trả lỗi: lỗi No model loaded đổi sang tiếng Việt kèm nút open_setup thay vì bị nuốt', async () => {
    const { w, vm } = await mountTauriWidget();
    const call = await typeAndSend(w, 'Có ai không?');

    // `handle_chat_completion_scoped` không gửi mảnh `done` khi lỗi; `invoke` bị từ chối bằng chuỗi.
    call.reject('No model loaded');

    await vi.waitFor(() => expect(lastAssistantBubble(w)).toContain('wg_no_model_loaded'));
    expect(lastAssistantBubble(w)).not.toContain('No model loaded');
    expect(vm.isThinking).toBe(false);
    expect(tauri.unlisteners.get(`ipc-stream:${call.reqId}`)).toHaveBeenCalledTimes(1);

    // K35 (BL-19): nút mở màn tải model gọi `open_setup` (nếu bị từ chối quyền ở widget thì lùi về `open_dashboard`)
    const setupBtn = w.get('[data-testid="open-setup-btn"]');
    expect(setupBtn.text()).toContain('wg_open_setup_btn');
    await setupBtn.trigger('click');
    await vi.waitFor(() =>
      expect(tauri.invoke.mock.calls.some((c) => c[0] === 'open_setup')).toBe(true),
    );
  });

  it('kết quả lệnh khác tới đúng nhánh của widget: cấu hình avatar và thẻ xác nhận gửi tin', async () => {
    ipcResults.get_config = {
      ui: { avatarMode: '2D', activeModel: { filename: 'models/live2d/pio.json', type: '2d' } },
    };
    ipcResults['message:pending'] = {
      drafts: [
        {
          draft_id: 'dr_tauri',
          platform: 'telegram',
          display_name: 'Minh',
          handle: '123456789',
          text: 'tối nay họp',
        },
      ],
    };
    ipcResults['message:confirm'] = { sent: true, detail: 'Đã gửi cho Minh qua telegram' };

    const { w, vm } = await mountTauriWidget();

    // `get_config` → `config_data` → `applyWidgetConfig`.
    await vi.waitFor(() => expect(vm.engineMode).toBe('2D'));

    // `message:pending` → `message:pending_response` → thẻ xác nhận hiện.
    await vi.waitFor(() => expect(w.find('.draft-card').exists()).toBe(true));
    expect(w.find('.draft-card').text()).toContain('Minh');
    expect(w.find('.draft-card').text()).toContain('123456789');

    await w.get('.draft-btn-send').trigger('click');
    expect(nativeCallArgs('message:confirm')).toEqual([{ draftId: 'dr_tauri' }]);

    // `message:confirm` → `message:confirm_response`: thẻ đóng, nút không kẹt, câu xác nhận hiện.
    await vi.waitFor(() => expect(vm.pendingDraft).toBeNull());
    expect(vm.draftBusy).toBe(false);
    expect(lastAssistantBubble(w)).toContain('Đã gửi cho Minh qua telegram');
  });

  it('lệnh thất bại thành sự kiện <lệnh>_error, không khoá nút gửi', async () => {
    ipcResults['message:pending'] = {
      drafts: [
        { draft_id: 'dr_old', platform: 'telegram', display_name: 'An', handle: '42', text: 'hi' },
      ],
    };
    ipcResults['message:confirm'] = new Error('Draft dr_old not found or expired');

    const { w, vm } = await mountTauriWidget();
    await vi.waitFor(() => expect(w.find('.draft-card').exists()).toBe(true));

    await w.get('.draft-btn-send').trigger('click');

    await vi.waitFor(() => expect(lastAssistantBubble(w)).toContain('Draft dr_old not found or expired'));
    expect(vm.draftBusy).toBe(false);
    // Lỗi mạng thì bấm lại được: thẻ vẫn còn.
    expect(vm.pendingDraft?.draft_id).toBe('dr_old');
  });

  it('không bao giờ rơi xuống WebSocket trong Tauri kể cả khi voice_subscribe thất bại (N4)', async () => {
    const wsSpy = vi.fn();
    class NoWsInTauri {
      constructor(url: string) {
        wsSpy(url);
      }
    }
    vi.stubGlobal('WebSocket', NoWsInTauri);

    try {
      // 1. Trường hợp bình thường: voice_subscribe thành công -> 0 lần mở WebSocket
      const { w } = await mountTauriWidget();
      expect(wsSpy).not.toHaveBeenCalled();
      w.unmount();
      wrapper = null;

      // 2. Trường hợp voice_subscribe ném lỗi: phải dừng ở engineStatus = 'error', tuyệt đối không mở ws://127.0.0.1:0/ws
      tauri.invoke.mockImplementationOnce(async (cmd: string) => {
        if (cmd === 'voice_subscribe') {
          throw new Error('voice channel unavailable');
        }
        return {};
      });

      const { useWidgetTransport } = await import('../../src/composables/useWidgetTransport');
      const engineStatus = ref('idle');
      const transport = useWidgetTransport({
        platform: new TauriAdapter(),
        engineStatus,
        onConnected: vi.fn(),
        onDisconnected: vi.fn(),
        onJsonMessage: vi.fn(),
        onSpeakerBinary: vi.fn(),
        onFlushBinary: vi.fn(),
      });

      await transport.connectWebSocket();
      expect(engineStatus.value).toBe('error');
      expect(wsSpy).not.toHaveBeenCalled();
      transport.closeTransport();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('N23c: nhận Speaker kèm seq_id truyền tới speaker và gửi native_ipc_call voice:ack_playing khi chunk phát hết', async () => {
    await mountTauriWidget();
    expect(voiceChannel).not.toBeNull();

    voiceChannel!.onmessage?.({
      type: 'Speaker',
      data: { turn_epoch: 3, seq_id: 12, sample_rate: 24000, samples: [0.25, -0.25] },
    });
    expect(speakerMock.enqueueSpeakerPayload).toHaveBeenCalledTimes(1);
    expect(speakerMock.enqueueSpeakerPayload.mock.calls[0][1]).toEqual({ seqId: 12 });

    speakerMock.lastOptions?.onChunkEnded?.({ turnEpoch: 3, seqId: 12 });
    await vi.waitFor(() =>
      expect(nativeCallArgs('voice:ack_playing')).toEqual([{ turn_epoch: 3, seq_id: 12 }])
    );
  });

  it('N23c: vắng seq_id trên Speaker (lõi cũ) thì không gắn meta seqId và không gửi ack; lỗi IPC không làm sập widget', async () => {
    ipcResults['voice:ack_playing'] = new Error('ack failed');
    await mountTauriWidget();
    expect(voiceChannel).not.toBeNull();

    // Thiếu seq_id -> meta là undefined
    voiceChannel!.onmessage?.({
      type: 'Speaker',
      data: { turn_epoch: 3, sample_rate: 24000, samples: [0.1] },
    });
    expect(speakerMock.enqueueSpeakerPayload).toHaveBeenCalledTimes(1);
    expect(speakerMock.enqueueSpeakerPayload.mock.calls[0][1]).toBeUndefined();
    expect(nativeCallArgs('voice:ack_playing')).toHaveLength(0);

    // Lỗi từ voice:ack_playing được bắt bằng .catch() không ném unhandled rejection
    expect(() =>
      speakerMock.lastOptions?.onChunkEnded?.({ turnEpoch: 3, seqId: 99 })
    ).not.toThrow();
    await Promise.resolve();
    await Promise.resolve();
    expect(nativeCallArgs('voice:ack_playing')).toEqual([{ turn_epoch: 3, seq_id: 99 }]);
  });

  it('U20 PR 3: ẩn badge khi active=false, hiện "● Đang ghi" khi consent:changed active=true, 1 nhấp gửi consent:revoke và ẩn ngay', async () => {
    ipcResults['consent:get'] = { granted: false, active: false, updatedAt: null, pausedReason: null };
    ipcResults['consent:revoke'] = {
      granted: false,
      active: false,
      updatedAt: 1700001000,
      pausedReason: null,
      purgedRows: 3,
      walTruncated: true,
    };

    const { w } = await mountTauriWidget();
    await vi.waitFor(() => expect(nativeCallArgs('consent:get')).toHaveLength(1));
    await vi.waitFor(() => expect(tauri.listeners.has('consent:changed')).toBe(true));

    // Mặc định fail-closed: không hiện badge
    expect(w.find('[data-testid="u20-recording-badge"]').exists()).toBe(false);

    // Khi đang tạm dừng vì game mode (granted=true, active=false) -> KHÔNG hiện "Đang ghi"
    tauri.listeners.get('consent:changed')!({
      payload: { granted: true, active: false, pausedReason: 'game_mode' },
    });
    await nextTick();
    expect(w.find('[data-testid="u20-recording-badge"]').exists()).toBe(false);

    // Khi collector thật sự ghi (granted=true, active=true) -> hiện badge không thể ẩn
    tauri.listeners.get('consent:changed')!({
      payload: { granted: true, active: true, pausedReason: null },
    });
    await nextTick();
    const badge = w.find('[data-testid="u20-recording-badge"]');
    expect(badge.exists()).toBe(true);
    expect(badge.text()).toContain('Đang ghi');

    // Broadcast từ consent:purge ({ deletedRows, walTruncated }, không có active/granted)
    // TUYỆT ĐỐI KHÔNG được ẩn đèn báo trong lúc collector vẫn đang ghi!
    tauri.listeners.get('consent:changed')!({
      payload: { deletedRows: 12, walTruncated: true },
    });
    await nextTick();
    expect(w.find('[data-testid="u20-recording-badge"]').exists()).toBe(true);

    // Nhấp 1 lần vào badge -> gửi consent:revoke và ẩn badge tức thì
    await badge.trigger('click');
    await vi.waitFor(() => expect(nativeCallArgs('consent:revoke')).toHaveLength(1));
    await nextTick();
    expect(w.find('[data-testid="u20-recording-badge"]').exists()).toBe(false);
  });

  it('U20-FU (D40): phản hồi consent:get cũ (active=false) tới sau sự kiện consent:changed (active=true) không được tắt đèn "Đang ghi"', async () => {
    let resolveConsentGet: ((val: unknown) => void) | null = null;
    const baseImpl = tauri.invoke.getMockImplementation()!;
    tauri.invoke.mockImplementation((cmd: string, args: Record<string, unknown> = {}) => {
      if (cmd === 'native_ipc_call' && args.command === 'consent:get') {
        return new Promise((resolve) => {
          resolveConsentGet = resolve;
        });
      }
      return baseImpl(cmd, args);
    });

    const { w } = await mountTauriWidget();
    await vi.waitFor(() => expect(tauri.listeners.has('consent:changed')).toBe(true));
    await vi.waitFor(() => expect(resolveConsentGet).not.toBeNull());

    // Sự kiện FIFO active=true tới trong lúc consent:get lúc mount vẫn đang bay (chưa cần stateSeq)
    tauri.listeners.get('consent:changed')!({
      payload: { granted: true, active: true, pausedReason: null },
    });
    await nextTick();
    expect(w.find('[data-testid="u20-recording-badge"]').exists()).toBe(true);

    // Phản hồi consent:get cũ (active=false) tới SAU -> tuyệt đối không tắt badge!
    resolveConsentGet!({ granted: true, active: false, updatedAt: null, pausedReason: null });
    await flushPromises();
    await nextTick();
    expect(w.find('[data-testid="u20-recording-badge"]').exists()).toBe(true);

    // Sự kiện thu hồi mới hơn (stateSeq=3) tắt badge ngay, sau đó sự kiện cũ hơn (stateSeq=2) không bật lại được
    tauri.listeners.get('consent:changed')!({
      payload: { granted: false, active: false, pausedReason: null, stateSeq: 3 },
    });
    await nextTick();
    expect(w.find('[data-testid="u20-recording-badge"]').exists()).toBe(false);

    tauri.listeners.get('consent:changed')!({
      payload: { granted: true, active: true, pausedReason: null, stateSeq: 2 },
    });
    await nextTick();
    expect(w.find('[data-testid="u20-recording-badge"]').exists()).toBe(false);
  });

  it('D22 voice:route_changed qua Tauri Channel: chuyển sang cốc tắt mic desktop + hiện chỉ báo, rời cốc trả lại', async () => {
    const { w } = await mountTauriWidget();
    expect(voiceChannel?.onmessage).toBeTypeOf('function');
    expect(w.find('[data-testid="cup-route-indicator"]').exists()).toBe(false);

    const micBtn = w.get('[data-testid="desktop-mic-btn"]');
    expect(micBtn.attributes('disabled')).toBeUndefined();

    voiceMock.startPipeline.mockClear();
    voiceMock.toggleVoice.mockClear();
    speakerMock.flush.mockClear();

    // Lõi (#73) đẩy VoiceIpcEvent::TextEvent { event: "voice:route_changed", payload: { active: "cup", ... } }
    voiceChannel?.onmessage?.({
      type: 'TextEvent',
      data: {
        event: 'voice:route_changed',
        payload: { active: 'cup', device_id: 'cup-desk-01' },
      },
    });
    await nextTick();

    expect(voiceMock.setVoiceRoute).toHaveBeenCalledWith('cup', 'cup-desk-01');
    expect(speakerMock.flush).toHaveBeenCalledTimes(1);
    const indicator = w.find('[data-testid="cup-route-indicator"]');
    expect(indicator.exists()).toBe(true);
    expect(indicator.text()).toContain('wg_listening_via_cup');
    expect(micBtn.attributes('disabled')).toBeDefined();

    // Bấm nút mic khi cốc đang giữ tuyến tuyệt đối không được mở lại mic desktop
    await micBtn.trigger('click');
    expect(voiceMock.startPipeline).not.toHaveBeenCalled();
    expect(voiceMock.toggleVoice).not.toHaveBeenCalled();

    // Cốc ngắt kết nối → lõi đẩy active: "desktop"
    voiceChannel?.onmessage?.({
      type: 'TextEvent',
      data: {
        event: 'voice:route_changed',
        payload: { active: 'desktop', device_id: null },
      },
    });
    await nextTick();

    expect(voiceMock.setVoiceRoute).toHaveBeenCalledWith('desktop', null);
    expect(w.find('[data-testid="cup-route-indicator"]').exists()).toBe(false);
    expect(micBtn.attributes('disabled')).toBeUndefined();
  });
});
