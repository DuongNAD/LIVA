/**
 * useGateway.test.ts — Unit Tests (N4 / QD-N4: Tauri IPC only, zero WebSocket 8002)
 * =================================================================================
 * Kiểm tra hành vi của useGateway ở cả hai biên:
 *   - Ngoài Tauri: tuyệt đối không khởi tạo WebSocket, sendMsg trả false, nhả loading
 *   - Trong Tauri: kết nối qua `native_ipc_call` / `native_ipc_call_stream`,
 *     ánh xạ đủ nhánh `mapTauriResponse`, dọn dẹp stream và callback khi destroy()
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

// ─── Mock logger ───
vi.mock('../../src/utils/logger', () => ({
  logger: { info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

// ─── Mock liva-common types (type-only imports) ───
vi.mock('liva-common', () => ({}));

// ─── Hoisted Tauri API mocks (tránh race khi nhiều dynamic import() chạy song song trong Vitest 4) ───
const tauriInvokeSpy = vi.fn();
const tauriListenSpy = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => tauriInvokeSpy(...args),
}));
vi.mock('@tauri-apps/api/event', () => ({
  listen: (...args: unknown[]) => tauriListenSpy(...args),
}));

// ─── Spy WebSocket constructor để khẳng định N4 không bao giờ gọi `new WebSocket(...)` ───
const wsConstructorSpy = vi.fn();
class GuardedWebSocket {
  static OPEN = 1;
  static CLOSED = 3;
  constructor(url: string) {
    wsConstructorSpy(url);
  }
}
vi.stubGlobal('WebSocket', GuardedWebSocket);

import {
  bootstrapCommandsForPrincipal,
  gatewayPrincipalForPath,
  useGateway,
} from '../../src/composables/useGateway';

describe('useGateway — principal boundary & N4 non-Tauri guard', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('maps only known entry points to privileged principals', () => {
    expect(gatewayPrincipalForPath('/widget.html')).toBe('widget');
    expect(gatewayPrincipalForPath('/dashboard.html')).toBe('dashboard');
    expect(gatewayPrincipalForPath('/')).toBe('widget');
    expect(gatewayPrincipalForPath('/preview/admin.html')).toBe('remote');
  });

  it('does not bootstrap admin data in the widget', () => {
    const widgetCommands = bootstrapCommandsForPrincipal('widget');
    expect(widgetCommands).toContain('get_config');
    expect(widgetCommands).not.toContain('get_memory_data');
    expect(widgetCommands).not.toContain('get_tasks');
    expect(widgetCommands).not.toContain('get_skills_list');

    expect(bootstrapCommandsForPrincipal('dashboard')).toContain('get_memory_data');
    expect(bootstrapCommandsForPrincipal('remote')).toEqual([]);
  });

  it('never opens WebSocket outside Tauri and fails closed on sendMsg (N4 / QD-N4)', () => {
    const gw = useGateway();
    gw.init();

    expect(wsConstructorSpy).not.toHaveBeenCalled();
    expect(gw.getRawWs()).toBeNull();
    expect(gw.isConnected.value).toBe(false);
    expect(gw.isProfileLoading.value).toBe(false);
    expect(gw.sendMsg('get_config')).toBe(false);

    gw.askVision('màn hình có gì?');
    expect(gw.visionBusy.value).toBe(false);
    expect(gw.visionError.value).toBe('not_connected');

    gw.startScreenWatch();
    expect(gw.watchStarting.value).toBe(false);
    expect(gw.watchError.value).toContain('Chưa kết nối');
    gw.stopScreenWatch();

    gw.destroy();
  });

  it('rejects saveUserProfile outside Tauri and does not falsely mutate userProfile (BL-15)', async () => {
    const gw = useGateway();
    gw.userProfile.value = {};
    await expect(gw.saveUserProfile({ name: 'An', language: 'vi-VN' })).rejects.toThrow(
      /Chưa kết nối tới lõi LIVA/i,
    );
    expect(gw.userProfile.value).toEqual({});
    await expect(gw.updateConfig({ general: { language: 'en' } } as any)).rejects.toThrow(
      /Chưa kết nối tới lõi LIVA/i,
    );
    expect(wsConstructorSpy).not.toHaveBeenCalled();
  });

  it('exposes all required reactive refs and safe callback registration/unregistration', () => {
    const gw = useGateway();
    expect(gw.isConnected).toBeDefined();
    expect(gw.configData).toBeDefined();
    expect(gw.aiConfig).toBeDefined();
    expect(gw.voiceStatus).toBeDefined();
    expect(gw.voiceProfiles).toBeDefined();
    expect(gw.systemStatus).toBeDefined();
    expect(gw.skillsList).toBeDefined();
    expect(gw.tasksList).toBeDefined();
    expect(gw.avatarModels3D).toBeDefined();
    expect(gw.avatarModels2D).toBeDefined();
    expect(gw.gpuSetupStatus).toBeDefined();
    expect(gw.userProfile).toBeDefined();
    expect(gw.isProfileLoading).toBeDefined();
    expect(gw.memoryData).toBeDefined();

    const cb = vi.fn();
    expect(() => gw.onTaskPlanReply(cb)).not.toThrow();
    expect(() => gw.onSkillCheckResult(cb)).not.toThrow();
    expect(() => gw.onAllSkillsCheckComplete(cb)).not.toThrow();
    expect(() => gw.onMemoryResetResult(cb)).not.toThrow();
    expect(() => gw.onMemoryUpdated(cb)).not.toThrow();
    expect(() => gw.onExpertSuggestion(cb)).not.toThrow();

    expect(() => {
      gw.offTaskPlanReply(cb);
      gw.offSkillCheckResult(cb);
      gw.offSkillCheckResult();
      gw.offAllSkillsCheckComplete(cb);
      gw.offAllSkillsCheckComplete();
      gw.offMemoryResetResult(cb);
      gw.offMemoryResetResult();
      gw.offMemoryUpdated(cb);
      gw.offMemoryUpdated();
      gw.offExpertSuggestion(cb);
      gw.offExpertSuggestion();
      gw.destroy();
    }).not.toThrow();
  });
});

describe('useGateway — Tauri IPC transport & mapTauriResponse (N4)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    tauriInvokeSpy.mockReset();
    tauriListenSpy.mockReset();
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    vi.resetModules();
  });

  it('connects via Tauri IPC without ever instantiating WebSocket and maps all IPC responses', async () => {
    vi.resetModules();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    const responses: Record<string, unknown> = {
      get_config: { ai: { provider: 'local' }, voice: { voiceName: 'vi-vais' } },
      get_ai_config: { ai: { provider: 'cloud' } },
      get_voice_status: { voice: { pitch: 1.1 } },
      get_voice_profiles: { profiles: ['vi-VN-default', { id: 'en', name: 'EN', language: 'en-US', isActive: true }] },
      'voice:list_vieneu_voices': {
        voices: [{ name: 'linh', description: 'VN', gender: 'f', region: 'south', style: 'calm', is_default: true }],
        current: 'linh',
        enabled: true,
        applied: 'Đã nạp',
      },
      'consent:get': { granted: true, active: true, updatedAt: 1700000000 },
      get_avatar_models: { models3d: [{ name: 'lyra.vrm' }], models2d: [{ name: 'pio.json' }] },
      get_system_status: { cpuUsage: 18 },
      get_preflight_status: {
        items: [
          { name: 'Vision', available: false, status: 'debug', consequence: 'build release' },
          { name: 'bad', available: 'yes', status: 'bad', consequence: '' },
        ],
      },
      get_skills_list: { skills: [{ name: 'search' }] },
      get_tasks: { tasks: [{ title: 't1' }] },
      get_user_profile: { name: 'Minh', language: 'vi-VN' },
      get_memory_data: { l0: [], l0_5: '', facts: [{ key: 'k1', value: 'v1', memoryStrength: 1 }], events: [], vectors: [] },
      delete_memory_fact: { success: true },
      consolidate_memory: { ok: true },
      reset_memory: { reset: true },
      task_plan_chat: { taskId: 't1', message: 'plan ready', done: true },
      'vision:ask': { text: 'Màn hình đang mở IDE' },
      ai_expert_suggestion: { goi_y_expert: true, do_kho: 'kho', user_text: 'Viết thuật toán' },
    };

    tauriInvokeSpy.mockImplementation(async (cmd: string, args: { command: string }) => {
      if (cmd === 'native_ipc_call') {
        return responses[args.command] ?? { success: true };
      }
      return { success: true };
    });

    const { useGateway: useTauriGateway } = await import('../../src/composables/useGateway');
    const gw = useTauriGateway();

    const memUpdatedCb = vi.fn();
    const memResetCb = vi.fn();
    const taskPlanCb = vi.fn();
    const expertCb = vi.fn();
    const unsubTask = gw.onTaskPlanReply(taskPlanCb);
    gw.onMemoryUpdated(memUpdatedCb);
    gw.onMemoryResetResult(memResetCb);
    gw.onExpertSuggestion(expertCb);

    gw.init();
    expect(gw.isConnected.value).toBe(true);
    expect(gw.getRawWs()).toBeNull();
    expect(wsConstructorSpy).not.toHaveBeenCalled();

    gw.sendMsg('voice:list_vieneu_voices');
    gw.sendMsg('consent:get');
    gw.sendMsg('get_preflight_status');
    gw.sendMsg('get_skills_list');
    gw.sendMsg('get_tasks');
    gw.sendMsg('get_memory_data');
    gw.sendMsg('consolidate_memory');
    gw.sendMsg('reset_memory');
    gw.sendMsg('task_plan_chat', { taskId: 't1', stream: false });
    gw.sendMsg('ai_expert_suggestion');
    gw.askVision('mô tả');

    await vi.waitFor(() => expect(tauriInvokeSpy).toHaveBeenCalledWith('native_ipc_call', expect.objectContaining({ command: 'vision:ask' })));
    await vi.waitFor(() => expect(gw.visionAnswer.value).toBe('Màn hình đang mở IDE'));
    await vi.waitFor(() => expect(gw.memoryData.value.facts).toHaveLength(1));

    gw.sendMsg('delete_memory_fact', { key: 'k1' });
    await vi.waitFor(() => expect(gw.memoryData.value.facts).toHaveLength(0));

    expect(gw.configData.value.ai?.provider).toBe('local');
    expect(gw.aiConfig.value.provider).toBe('cloud');
    expect(gw.voiceProfiles.value).toHaveLength(2);
    expect(gw.vieneuCurrent.value).toBe('linh');
    expect(gw.observationConsent.value.granted).toBe(true);
    expect(gw.avatarModels3D.value).toEqual([{ name: 'lyra.vrm' }]);
    expect(gw.preflightReport.value).toEqual({
      items: [{ name: 'Vision', available: false, status: 'debug', consequence: 'build release' }],
    });
    expect(gw.skillsList.value).toEqual([{ name: 'search' }]);
    expect(gw.tasksList.value).toEqual([{ title: 't1' }]);
    expect(memUpdatedCb).toHaveBeenCalledTimes(1);
    expect(memResetCb).toHaveBeenCalledWith({ reset: true });
    expect(taskPlanCb).toHaveBeenCalledWith({ taskId: 't1', message: 'plan ready', done: true });
    expect(expertCb).toHaveBeenCalledWith({
      goi_y_expert: true,
      do_kho: 'kho',
      user_text: 'Viết thuật toán',
    });

    gw.clearExpertSuggestion();
    expect(gw.expertSuggestion.value).toBeNull();
    unsubTask();
    await gw.updateConfig({ general: { language: 'en' } } as any);
    await gw.saveUserProfile({ name: 'Minh', language: 'en' });
    expect(wsConstructorSpy).not.toHaveBeenCalled();
    gw.destroy();
    expect(gw.isConnected.value).toBe(false);
  });

  it('finishes vision immediately when native IPC rejects', async () => {
    vi.resetModules();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    tauriInvokeSpy.mockRejectedValue(
      new Error('Vision requires a release build (debug CRT assertion in the mmproj loader)'),
    );

    const { useGateway: useTauriGateway } = await import('../../src/composables/useGateway');
    const gw = useTauriGateway();
    gw.askVision();
    expect(gw.visionBusy.value).toBe(true);

    await vi.waitFor(() => expect(gw.visionBusy.value).toBe(false));
    expect(gw.visionError.value).toContain('Vision requires a release build');
    expect(wsConstructorSpy).not.toHaveBeenCalled();
  });

  it('awaits listen before invoke, triggers taskPlanReply callback, and unlistens on done/finally', async () => {
    vi.resetModules();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let listenerCallback: ((event: { payload: unknown }) => void) | null = null;
    const unlistenFn = vi.fn();
    tauriListenSpy.mockImplementation(async (_eventName: string, cb: (event: { payload: unknown }) => void) => {
      listenerCallback = cb;
      return unlistenFn;
    });

    let invokeCalled = false;
    let listenCalledBeforeInvoke = false;
    tauriInvokeSpy.mockImplementation(async () => {
      if (tauriListenSpy.mock.calls.length > 0) {
        listenCalledBeforeInvoke = true;
      }
      invokeCalled = true;
      return { success: true };
    });

    const { useGateway: useTauriGateway } = await import('../../src/composables/useGateway');
    const gw = useTauriGateway();

    const replyCb = vi.fn();
    gw.onTaskPlanReply(replyCb);

    const sent = gw.sendMsg('task_plan_chat', { taskId: 'task-123', stream: true });
    expect(sent).toBe(true);

    await vi.waitFor(() => expect(invokeCalled).toBe(true));
    expect(listenCalledBeforeInvoke).toBe(true);
    expect(tauriListenSpy).toHaveBeenCalledWith(expect.stringMatching(/^ipc-stream:req_/), expect.any(Function));

    expect(listenerCallback).not.toBeNull();
    listenerCallback!({
      payload: {
        token: 'Hello world',
        done: false,
      },
    });

    expect(replyCb).toHaveBeenCalledWith({
      taskId: 'task-123',
      message: 'Hello world',
      done: false,
    });

    listenerCallback!({
      payload: {
        token: '',
        done: true,
      },
    });

    expect(unlistenFn).toHaveBeenCalled();
  });

  it('unregisters remaining active streams on destroy()', async () => {
    vi.resetModules();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    const unlistenFn = vi.fn();
    tauriListenSpy.mockResolvedValue(unlistenFn);
    let resolveInvoke: (val: unknown) => void = () => {};
    const invokePromise = new Promise((resolve) => { resolveInvoke = resolve; });
    tauriInvokeSpy.mockImplementation(() => invokePromise);

    const { useGateway: useTauriGateway } = await import('../../src/composables/useGateway');
    const gw = useTauriGateway();

    gw.sendMsg('task_plan_chat', { taskId: 'task-456', stream: true });
    await vi.waitFor(() => expect(tauriListenSpy).toHaveBeenCalled());

    gw.destroy();
    expect(unlistenFn).toHaveBeenCalled();

    resolveInvoke({ success: true });
  });

  it('handles nested streaming token format data.data.token and supports multiple listeners', async () => {
    vi.resetModules();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let listenerCallback: ((event: { payload: unknown }) => void) | null = null;
    const unlistenFn = vi.fn();
    tauriListenSpy.mockImplementation(async (_eventName: string, cb: (event: { payload: unknown }) => void) => {
      listenerCallback = cb;
      return unlistenFn;
    });

    tauriInvokeSpy.mockResolvedValue({ success: true });

    const { useGateway: useTauriGateway } = await import('../../src/composables/useGateway');
    const gw = useTauriGateway();

    const cb1 = vi.fn();
    const cb2 = vi.fn();
    const unsub1 = gw.onTaskPlanReply(cb1);
    gw.onTaskPlanReply(cb2);

    gw.sendMsg('task_plan_chat', { taskId: 'task-nested', stream: true });
    await vi.waitFor(() => expect(tauriListenSpy).toHaveBeenCalled());

    listenerCallback!({
      payload: {
        id: 'req_123',
        status: 'ok',
        data: { token: 'Nested token chunk', done: false },
      },
    });
    expect(cb1).toHaveBeenCalledTimes(1);
    expect(cb2).toHaveBeenCalledTimes(1);

    unsub1();
    listenerCallback!({
      payload: {
        id: 'req_123',
        status: 'ok',
        data: { token: '', done: true },
      },
    });
    expect(cb1).toHaveBeenCalledTimes(1);
    expect(cb2).toHaveBeenCalledTimes(2);
    expect(unlistenFn).toHaveBeenCalled();
  });

  it('prevents configData and userProfile store overwrites when backend mutation returns { success: true }', async () => {
    vi.resetModules();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let invokeHandler: ((command: string, args: Record<string, unknown>) => Promise<unknown>) | null = null;
    tauriInvokeSpy.mockImplementation((command: string, args: Record<string, unknown>) => {
      if (invokeHandler) return invokeHandler(command, args);
      return Promise.resolve({ success: true });
    });

    const { useGateway: useTauriGateway } = await import('../../src/composables/useGateway');
    const gw = useTauriGateway();

    invokeHandler = async (cmd) => {
      if (cmd === 'native_ipc_call') {
        return {
          ai: { provider: 'openai', model: 'gpt-4o' },
          general: { language: 'vi' },
        };
      }
      return { success: true };
    };

    gw.sendMsg('get_config');
    await vi.waitFor(() => expect(gw.configData.value.ai).toBeDefined());
    expect(gw.configData.value.ai?.provider).toBe('openai');

    invokeHandler = async () => ({ success: true });
    gw.sendMsg('update_config', { ai: { provider: 'anthropic', model: 'claude-3-5' } });

    await vi.waitFor(() => expect(gw.configData.value.ai?.provider).toBe('anthropic'));
    expect(gw.configData.value.general?.language).toBe('vi');

    gw.userProfile.value = { name: 'Alice', language: 'vi' };
    gw.sendMsg('update_user_profile', { language: 'en' });

    await vi.waitFor(() => expect(gw.userProfile.value?.language).toBe('en'));
    expect(gw.userProfile.value?.name).toBe('Alice');
  });

  it('U20 PR 3: syncs consent:stats, consent:purge, and Tauri consent:changed broadcast (and unregisters on destroy)', async () => {
    vi.resetModules();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let consentCb: ((event: { payload: unknown }) => void) | null = null;
    const unlistenConsent = vi.fn();
    tauriListenSpy.mockImplementation(async (eventName: string, cb: (event: { payload: unknown }) => void) => {
      if (eventName === 'consent:changed') consentCb = cb;
      return unlistenConsent;
    });
    tauriInvokeSpy.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === 'consent:stats') {
        return { granted: true, active: true, updatedAt: 1700002000, pausedReason: null, rows: 19, totalBytes: 32768 };
      }
      if (args?.command === 'consent:purge') {
        return { deletedRows: 19, walTruncated: true, rows: 0, totalBytes: 0 };
      }
      return {};
    });

    const { useGateway: useTauriGateway, bootstrapCommandsForPrincipal: bootFor } = await import(
      '../../src/composables/useGateway'
    );
    expect(bootFor('widget')).toContain('consent:get');
    expect(bootFor('widget')).not.toContain('consent:grant');
    expect(bootFor('widget')).not.toContain('consent:stats');
    expect(bootFor('widget')).not.toContain('consent:purge');
    expect(bootFor('dashboard')).toContain('consent:stats');

    const gw = useTauriGateway();
    gw.init();
    await vi.waitFor(() => expect(consentCb).not.toBeNull());

    gw.sendMsg('consent:stats');
    await vi.waitFor(() => expect(gw.observationConsent.value.rows).toBe(19));
    expect(gw.observationConsent.value.active).toBe(true);
    expect(gw.observationConsent.value.totalBytes).toBe(32768);

    gw.sendMsg('consent:purge');
    await vi.waitFor(() => expect(gw.observationConsent.value.rows).toBe(0));
    expect(gw.observationConsent.value.lastPurgedRows).toBe(19);

    consentCb!({ payload: { granted: false, active: false, pausedReason: null, purgedRows: 0 } });
    expect(gw.observationConsent.value.granted).toBe(false);
    expect(gw.observationConsent.value.active).toBe(false);

    gw.destroy();
    expect(unlistenConsent).toHaveBeenCalledTimes(1);
  });

  it('U20-FU (D40): đăng ký xong listen(consent:changed) TRƯỚC khi gửi consent:get lúc bootstrap và chặn phản hồi IPC cũ đè sự kiện mới', async () => {
    vi.resetModules();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let resolveListen: ((unlisten: () => void) => void) | null = null;
    let consentCb: ((event: { payload: unknown }) => void) | null = null;
    const unlistenConsent = vi.fn();
    tauriListenSpy.mockImplementation((eventName: string, cb: (event: { payload: unknown }) => void) => {
      if (eventName === 'consent:changed') {
        consentCb = cb;
        return new Promise<() => void>((resolve) => {
          resolveListen = resolve;
        });
      }
      return Promise.resolve(vi.fn());
    });

    let resolveGrant: ((val: unknown) => void) | null = null;
    let resolveStats: ((val: unknown) => void) | null = null;
    const invokedCommands: string[] = [];
    tauriInvokeSpy.mockImplementation((_cmd: string, args?: { command?: string }) => {
      const command = args?.command ?? '';
      invokedCommands.push(command);
      if (command === 'consent:grant') {
        return new Promise((resolve) => {
          resolveGrant = resolve;
        });
      }
      if (command === 'consent:stats') {
        return new Promise((resolve) => {
          resolveStats = resolve;
        });
      }
      return Promise.resolve({ granted: false, active: false });
    });

    const { useGateway: useTauriGateway } = await import('../../src/composables/useGateway');
    const gw = useTauriGateway();
    gw.init();

    // Khi listen('consent:changed') chưa resolve: lệnh nền khác vẫn chạy nhưng consent:get CHƯA được gửi
    await vi.waitFor(() => expect(invokedCommands).toContain('get_config'));
    expect(invokedCommands).not.toContain('consent:get');
    expect(resolveListen).not.toBeNull();

    // Giải phóng listen('consent:changed') -> sau đó consent:get mới được gửi
    resolveListen!(unlistenConsent);
    await vi.waitFor(() => expect(invokedCommands).toContain('consent:get'));

    // Kịch bản thứ tự ngược #1 (không cần stateSeq từ lõi): gửi consent:grant & consent:stats trước,
    // nhưng sự kiện active:true tới TRƯỚC khi IPC trả về.
    gw.sendMsg('consent:grant');
    gw.sendMsg('consent:stats');
    await vi.waitFor(() => expect(resolveGrant).not.toBeNull());
    await vi.waitFor(() => expect(resolveStats).not.toBeNull());

    consentCb!({ payload: { granted: true, active: true, pausedReason: null } });
    expect(gw.observationConsent.value.granted).toBe(true);
    expect(gw.observationConsent.value.active).toBe(true);

    // Phản hồi IPC grant (active: false) và stats (active: false, rows: 7) tới SAU:
    // đèn active PHẢI giữ true, đồng thời rows vẫn được gộp.
    resolveGrant!({ granted: true, active: false, pausedReason: null });
    resolveStats!({ granted: true, active: false, rows: 7, totalBytes: 2048 });
    await vi.waitFor(() => expect(gw.observationConsent.value.rows).toBe(7));
    expect(gw.observationConsent.value.granted).toBe(true);
    expect(gw.observationConsent.value.active).toBe(true);
    expect(gw.observationConsent.value.totalBytes).toBe(2048);

    // Kịch bản thứ tự ngược #2 (có stateSeq từ lõi): sự kiện stateSeq cũ hơn tới sau sự kiện mới -> bị bỏ qua
    consentCb!({ payload: { granted: true, active: true, pausedReason: null, stateSeq: 5 } });
    consentCb!({ payload: { granted: true, active: false, pausedReason: 'game_mode', stateSeq: 4 } });
    expect(gw.observationConsent.value.active).toBe(true);
    expect(gw.observationConsent.value.pausedReason).toBeNull();

    gw.destroy();
    expect(unlistenConsent).toHaveBeenCalledTimes(1);
  });

  it('không rò rỉ listener consent:changed khi init() -> destroy() -> init() nhanh trước khi listen() lần đầu resolve', async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = { invoke: vi.fn() };
    vi.resetModules();

    const pendingListens: Array<{
      cb: (e: { payload: unknown }) => void;
      resolve: (unlisten: () => void) => void;
    }> = [];
    tauriListenSpy.mockImplementation((eventName: string, cb: (e: { payload: unknown }) => void) => {
      if (eventName === 'consent:changed') {
        return new Promise<() => void>((resolve) => {
          pendingListens.push({ cb, resolve });
        });
      }
      return Promise.resolve(vi.fn());
    });
    tauriInvokeSpy.mockResolvedValue({ granted: false, active: false });

    const { useGateway: useTauriGateway } = await import('../../src/composables/useGateway');
    const gw = useTauriGateway();

    // Lần init thứ nhất (listen chưa resolve) -> destroy ngay -> init lần hai
    gw.init();
    await vi.waitFor(() => expect(pendingListens.length).toBe(1));
    gw.destroy();
    gw.init();
    await vi.waitFor(() => expect(pendingListens.length).toBe(2));

    const unlisten1 = vi.fn();
    const unlisten2 = vi.fn();

    // listen() lần 1 resolve muộn -> phải tự huỷ ngay và bỏ qua event cũ
    pendingListens[0].resolve(unlisten1);
    await vi.waitFor(() => expect(unlisten1).toHaveBeenCalledTimes(1));
    pendingListens[0].cb({ payload: { granted: true, active: true, stateSeq: 99 } });
    expect(gw.observationConsent.value.active).toBe(false);

    // listen() lần 2 resolve -> hoạt động bình thường và được huỷ sạch khi destroy
    pendingListens[1].resolve(unlisten2);
    await vi.waitFor(() => expect(tauriInvokeSpy).toHaveBeenCalledWith('native_ipc_call', expect.objectContaining({ command: 'consent:get' })));
    pendingListens[1].cb({ payload: { granted: true, active: true, stateSeq: 2 } });
    expect(gw.observationConsent.value.active).toBe(true);

    gw.destroy();
    expect(unlisten2).toHaveBeenCalledTimes(1);
  });
});
