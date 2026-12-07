/**
 * k67UseCupEdge.test.ts — K67 (TEST-UI-CUP-SETUPJS)
 * =================================================
 * Phủ các nhánh lỗi, mất kết nối, nối lại, hết hạn vé ghép đôi, ghép đôi lại,
 * thứ tự seq và vòng đời đăng ký sự kiện của `useCup.ts` (không sửa mã nguồn).
 */
import { defineComponent, h } from 'vue';
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { IPlatformAdapter } from '../../src/platform/IPlatformAdapter';
import {
  deriveCupMicStatus,
  formatCountdown,
  normalizeCupStatus,
  shouldAcceptCupStatusUpdate,
  shortFingerprint,
  useCup,
  type CupStatus,
  type CupStatusEventSubscriber,
} from '../../src/components/dashboard/cup/useCup';

vi.mock('../../src/utils/logger', () => ({
  logger: {
    info: vi.fn(),
    warn: vi.fn(),
    error: vi.fn(),
    debug: vi.fn(),
  },
}));

function makePlatform(
  invokeBackend: IPlatformAdapter['invokeBackend'],
  platformName: IPlatformAdapter['platformName'] = 'tauri',
): IPlatformAdapter {
  return {
    platformName,
    invokeBackend,
    onBackendEvent: vi.fn().mockResolvedValue(vi.fn()),
    pickFile: vi.fn().mockResolvedValue(null),
    pickFolder: vi.fn().mockResolvedValue(null),
    openExternalUrl: vi.fn().mockResolvedValue(undefined),
  } as unknown as IPlatformAdapter;
}

function makeStatus(overrides: Partial<CupStatus> = {}): CupStatus {
  return {
    enabled: true,
    running: true,
    bindAddr: '127.0.0.1:9443',
    serverFingerprint: 'abcdef0123456789abcdef0123456789',
    connected: true,
    activeDeviceId: 'cup-01',
    activeDeviceName: 'Cốc bàn làm việc',
    pairingOpen: false,
    pairedDevices: [],
    lastPresence: null,
    micMuted: false,
    micMuteSeq: 1,
    statusSeq: 1,
    startupError: null,
    ...overrides,
  };
}

function mountUseCup(options: Parameters<typeof useCup>[0] = {}) {
  let api!: ReturnType<typeof useCup>;
  const Host = defineComponent({
    setup() {
      api = useCup(options);
      return () => h('div');
    },
  });
  const wrapper = mount(Host);
  return { wrapper, api };
}

describe('K67 — useCup.ts pure helpers & edge branches', () => {
  it('shortFingerprint xử lý chuỗi rỗng, null/undefined, <=16 ký tự và >16 ký tự', () => {
    expect(shortFingerprint(null)).toBe('—');
    expect(shortFingerprint(undefined)).toBe('—');
    expect(shortFingerprint('')).toBe('—');
    expect(shortFingerprint('  abcd1234ef56  ')).toBe('abcd1234ef56');
    expect(shortFingerprint('1234567890abcdef')).toBe('1234567890abcdef');
    expect(shortFingerprint('1234567890abcdef12345678')).toBe('12345678…12345678');
  });

  it('formatCountdown và deriveCupMicStatus xử lý biên âm / chưa kết nối / không rõ', () => {
    expect(formatCountdown(-5)).toBe('00:00');
    expect(formatCountdown(65.9)).toBe('01:05');
    expect(deriveCupMicStatus(null)).toBe('unknown');
    expect(deriveCupMicStatus(makeStatus({ connected: false, micMuted: false }))).toBe('unknown');
    expect(deriveCupMicStatus(makeStatus({ connected: true, micMuted: true }))).toBe('muted');
    expect(deriveCupMicStatus(makeStatus({ connected: true, micMuted: false }))).toBe('listening');
    expect(deriveCupMicStatus(makeStatus({ connected: true, micMuted: null }))).toBe('unknown');
  });

  it('normalizeCupStatus từ chối payload sai kiểu và chuẩn hoá giá trị biên', () => {
    expect(normalizeCupStatus(null)).toBeNull();
    expect(normalizeCupStatus('bad')).toBeNull();
    expect(normalizeCupStatus({ running: true })).toBeNull();
    const norm = normalizeCupStatus({
      enabled: true,
      running: 1,
      bindAddr: 123,
      serverFingerprint: undefined,
      connected: 0,
      activeDeviceId: 42,
      activeDeviceName: null,
      pairingOpen: false,
      pairedDevices: 'not-array',
      micMuted: 'yes',
      micMuteSeq: 0,
      statusSeq: -3,
      startupError: 99,
    });
    expect(norm).toEqual({
      enabled: true,
      running: true,
      bindAddr: null,
      serverFingerprint: null,
      connected: false,
      activeDeviceId: null,
      activeDeviceName: null,
      pairingOpen: false,
      pairedDevices: [],
      lastPresence: null,
      micMuted: null,
      micMuteSeq: null,
      statusSeq: 0,
      startupError: null,
    });
  });

  it('shouldAcceptCupStatusUpdate xử lý đủ nhánh seq thiếu, trùng lặp event, tụt micMuteSeq và nối lại cùng thiết bị', () => {
    // statusSeq không khai báo (?? 0) và activeDeviceId undefined (?? null)
    const curNoOpt: CupStatus = {
      ...makeStatus({ connected: true, activeDeviceId: null }),
      micMuted: undefined,
      micMuteSeq: undefined,
      statusSeq: undefined,
    };
    const incNoOpt: CupStatus = {
      ...makeStatus({ connected: true, activeDeviceId: null }),
      micMuted: undefined,
      micMuteSeq: undefined,
      statusSeq: undefined,
    };
    // Event trùng hệt khi statusSeq = 0 nhưng watermark đã > 0 bị chặn ngay bước 1
    expect(
      shouldAcceptCupStatusUpdate(curNoOpt, incNoOpt, { lastStatusSeq: 2, lastMicMuteSeq: 0 }, 'event'),
    ).toBe(false);
    // RPC với statusSeq=0 khi activeDeviceId cùng null và watermark micMuteSeq > 0 -> incomingMicSeq === null bị chặn
    expect(
      shouldAcceptCupStatusUpdate(curNoOpt, incNoOpt, { lastStatusSeq: 2, lastMicMuteSeq: 3 }, 'rpc'),
    ).toBe(false);

    // Event trùng khớp statusSeq & cả hai micMuteSeq/micMuted đều undefined -> bước 3 trả false
    const curSameSeq: CupStatus = {
      ...makeStatus({ connected: true, statusSeq: 5 }),
      micMuted: undefined,
      micMuteSeq: undefined,
    };
    const incSameSeq: CupStatus = {
      ...makeStatus({ connected: true, statusSeq: 5 }),
      micMuted: undefined,
      micMuteSeq: undefined,
    };
    expect(
      shouldAcceptCupStatusUpdate(curSameSeq, incSameSeq, { lastStatusSeq: 5, lastMicMuteSeq: 0 }, 'event'),
    ).toBe(false);

    // Nối lại cùng thiết bị nhưng statusSeq TĂNG (5 -> 6): chấp nhận dù micMuteSeq quay lại null/1
    const curConnected = makeStatus({ connected: true, activeDeviceId: 'cup-01', statusSeq: 5, micMuteSeq: 9 });
    const incReconnected = makeStatus({ connected: true, activeDeviceId: 'cup-01', statusSeq: 6, micMuteSeq: 1 });
    expect(
      shouldAcceptCupStatusUpdate(curConnected, incReconnected, { lastStatusSeq: 5, lastMicMuteSeq: 9 }, 'event'),
    ).toBe(true);
  });
});

describe('K67 — useCup.ts mất kết nối, nối lại, hết hạn, ghép đôi lại & lỗi IPC', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('loadStatus xử lý payload sai, lỗi non-Error, và bỏ qua phản hồi RPC tới trễ (race condition)', async () => {
    let resolveFirst!: (val: unknown) => void;
    let rejectThird!: (err: unknown) => void;
    let callIdx = 0;

    const invoke = vi.fn().mockImplementation(() => {
      callIdx += 1;
      if (callIdx === 1) {
        return new Promise((res) => {
          resolveFirst = res;
        });
      }
      if (callIdx === 2) {
        return Promise.resolve(makeStatus({ statusSeq: 2, activeDeviceId: 'cup-new' }));
      }
      if (callIdx === 3) {
        return new Promise((_, rej) => {
          rejectThird = rej;
        });
      }
      if (callIdx === 4) {
        return Promise.resolve(null);
      }
      return Promise.reject('mất kết nối máy chủ');
    });

    const { wrapper, api } = mountUseCup({ platform: makePlatform(invoke) });

    // 1. Gọi loadStatus 1 (chậm) rồi gọi ngay loadStatus 2 (nhanh hơn) -> kết quả 1 bị bỏ qua (seq !== loadSeq)
    const p1 = api.loadStatus();
    const p2 = api.loadStatus();
    await p2;
    expect(api.status.value?.activeDeviceId).toBe('cup-new');
    expect(api.loading.value).toBe(false);

    resolveFirst(makeStatus({ statusSeq: 99, activeDeviceId: 'cup-stale' }));
    await p1;
    expect(api.status.value?.activeDeviceId).toBe('cup-new');

    // 2. Gọi loadStatus 3 (chậm rồi reject) bị đè bởi loadStatus 4 (trả null -> xóa status.value ở nguồn rpc)
    const p3 = api.loadStatus();
    const p4 = api.loadStatus();
    await p4;
    expect(api.status.value).toBeNull();

    rejectThird('lỗi trễ của phiên cũ');
    await p3;
    expect(api.error.value).toBeNull();

    // 3. Lỗi dạng string (non-Error) cập nhật error.value qua String(e)
    await api.loadStatus();
    expect(api.error.value).toBe('mất kết nối máy chủ');
    expect(api.loading.value).toBe(false);

    wrapper.unmount();
  });

  it('applyStatusEvent cập nhật micMuteSeq tăng dần, bỏ payload hỏng, và tự xoá vé khi pairingOpen=false', async () => {
    let nowMs = 1_000_000;
    const invoke = vi.fn().mockImplementation(async (cmd: string, args?: { command?: string }) => {
      if (cmd === 'native_ipc_call' && args?.command === 'cup:pair_start') {
        return {
          code: '123456',
          qrUri: 'liva://pair?c=123456',
          expiresInSecs: 60,
          serverFingerprint: 'fp-1',
          bindAddr: '127.0.0.1:9443',
        };
      }
      return null;
    });

    const { wrapper, api } = mountUseCup({
      platform: makePlatform(invoke),
      now: () => nowMs,
    });

    // Bắt đầu phiên ghép đôi khi status.value vẫn là null (phủ nhánh status.value === null)
    expect(await api.startPairing('  192.168.1.9  ')).toBe(true);
    expect(api.ticket.value?.code).toBe('123456');
    expect(api.remainingSecs.value).toBe(60);

    // Event không hợp lệ không được làm hỏng trạng thái
    expect(api.applyStatusEvent({ bad: true })).toBe(false);

    // Event trạng thái hợp lệ: connected + pairingOpen=false -> tự gọi clearTicket()
    expect(
      api.applyStatusEvent(
        makeStatus({
          statusSeq: 4,
          connected: true,
          activeDeviceId: 'cup-A',
          micMuted: false,
          micMuteSeq: 2,
          pairingOpen: false,
        }),
      ),
    ).toBe(true);
    expect(api.ticket.value).toBeNull();
    expect(api.remainingSecs.value).toBe(0);

    // Cùng statusSeq=4, cùng thiết bị, micMuteSeq tăng 2 -> 5 -> cập nhật watermark (nhánh else if)
    expect(
      api.applyStatusEvent(
        makeStatus({
          statusSeq: 4,
          connected: true,
          activeDeviceId: 'cup-A',
          micMuted: true,
          micMuteSeq: 5,
          pairingOpen: false,
        }),
      ),
    ).toBe(true);
    expect(api.status.value?.micMuted).toBe(true);
    expect(api.status.value?.micMuteSeq).toBe(5);

    // Cùng thiết bị nhưng activeDeviceId đổi sang null với statusSeq=4 -> chấp nhận (không cùng thiết bị)
    expect(
      api.applyStatusEvent(
        makeStatus({
          statusSeq: 4,
          connected: true,
          activeDeviceId: null,
          micMuted: false,
          micMuteSeq: 1,
        }),
      ),
    ).toBe(true);
    expect(api.status.value?.activeDeviceId).toBeNull();

    // Mất kết nối (connected: false) -> reset lastMicMuteSeq = 0
    expect(
      api.applyStatusEvent(
        makeStatus({
          statusSeq: 5,
          connected: false,
          activeDeviceId: null,
          micMuted: null,
          micMuteSeq: null,
        }),
      ),
    ).toBe(true);
    expect(api.status.value?.connected).toBe(false);

    wrapper.unmount();
  });

  it('ghép đôi lại, hết thời gian vé (TTL=0 và đếm ngược về 0), phản hồi sai, huỷ và gỡ ghép đôi lỗi', async () => {
    let nowMs = 5_000_000;
    let pairCalls = 0;

    const invoke = vi.fn().mockImplementation(async (_cmd: string, args?: { command?: string; payload?: Record<string, unknown> }) => {
      switch (args?.command) {
        case 'cup:pair_start':
          pairCalls += 1;
          if (pairCalls === 1) {
            // Thiếu expiresInSecs/serverFingerprint/bindAddr -> dùng mặc định 120, '', ''
            return { code: 'AAA111', qrUri: 'liva://pair?c=1' };
          }
          if (pairCalls === 2) {
            // Ghép đôi lại khi bộ đếm cũ đang chạy (phủ clearInterval trong startCountdown)
            return { code: 'BBB222', qrUri: 'liva://pair?c=2', expiresInSecs: 2 };
          }
          if (pairCalls === 3) {
            // Hết hạn ngay (TTL <= 0)
            return { code: 'CCC333', qrUri: 'liva://pair?c=3', expiresInSecs: 0 };
          }
          // Phản hồi hỏng (thiếu qrUri)
          return { code: 'BAD' };
        case 'cup:pair_cancel':
          if (pairCalls >= 4) {
            throw 'không huỷ được phiên ghép đôi';
          }
          return { cancelled: true, wasOpen: true };
        case 'cup:unpair':
          if (args.payload?.deviceId === 'fail-dev' || args.payload?.all === true) {
            throw new Error('Gỡ ghép đôi thất bại');
          }
          return { unpaired: true, removedDeviceIds: ['ok-dev'], disconnectedActive: false };
        case 'cup:status':
          return makeStatus({ pairedDevices: [] });
        default:
          return null;
      }
    });

    const { wrapper, api } = mountUseCup({
      platform: makePlatform(invoke),
      now: () => nowMs,
    });

    // 1. Lần ghép đôi 1: mặc định 120s
    expect(await api.startPairing()).toBe(true);
    expect(api.ticket.value).toEqual({
      code: 'AAA111',
      qrUri: 'liva://pair?c=1',
      expiresInSecs: 120,
      serverFingerprint: '',
      bindAddr: '',
    });

    // 2. Ghép đôi lại khi timer đang chạy -> thay bằng vé 2s
    expect(await api.startPairing()).toBe(true);
    expect(api.ticket.value?.code).toBe('BBB222');
    expect(api.remainingSecs.value).toBe(2);

    // Nhảy 1 giây -> còn 1 giây; nhảy tiếp 2 giây -> hết hạn tự xoá vé
    nowMs += 1000;
    vi.advanceTimersByTime(1000);
    expect(api.remainingSecs.value).toBe(1);
    nowMs += 2000;
    vi.advanceTimersByTime(1000);
    expect(api.ticket.value).toBeNull();
    expect(api.remainingSecs.value).toBe(0);

    // 3. TTL <= 0 -> clearTicket ngay lập tức
    expect(await api.startPairing()).toBe(true);
    expect(api.ticket.value).toBeNull();

    // 4. cancelPairing khi status.value === null -> thành công
    expect(await api.cancelPairing()).toBe(true);

    // 5. Phản hồi pair_start không hợp lệ -> actionError + trả false
    expect(await api.startPairing()).toBe(false);
    expect(api.actionError.value).toContain('Phản hồi ghép đôi không hợp lệ');

    // 6. cancelPairing bị lỗi -> trả false & gán actionError
    expect(await api.cancelPairing()).toBe(false);
    expect(api.actionError.value).toBe('không huỷ được phiên ghép đôi');

    // 7. unpairDevice rỗng / trắng -> trả false ngay, không gọi IPC
    const beforeCalls = invoke.mock.calls.length;
    expect(await api.unpairDevice('   ')).toBe(false);
    expect(invoke.mock.calls.length).toBe(beforeCalls);

    // 8. unpairDevice lỗi & unpairAll lỗi
    expect(await api.unpairDevice('fail-dev')).toBe(false);
    expect(api.actionError.value).toBe('Gỡ ghép đôi thất bại');
    expect(await api.unpairAll()).toBe(false);
    expect(api.actionError.value).toBe('Gỡ ghép đôi thất bại');

    // 9. tickCountdown khi ticket đã bị xoá ngoài ý muốn (mô phỏng clear thủ công ref)
    pairCalls = 1;
    expect(await api.startPairing()).toBe(true);
    api.ticket.value = null;
    vi.advanceTimersByTime(1000);
    expect(api.remainingSecs.value).toBe(0);

    wrapper.unmount();
  });

  it('subscribeStatusEvents xử lý custom subscriber, chống đăng ký lặp, lỗi đăng ký, nền tảng web và race khi unmount', async () => {
    // 1. Custom subscriber + gọi lặp + lỗi unlisten khi unmount
    let capturedHandler: ((p: unknown) => void) | null = null;
    const unlistenThrow = vi.fn().mockRejectedValue(new Error('unlisten failed'));
    const subscriber: CupStatusEventSubscriber = vi.fn(async (handler) => {
      capturedHandler = handler;
      return unlistenThrow;
    });

    const m1 = mountUseCup({
      platform: makePlatform(vi.fn()),
      subscribeStatusEvent: subscriber,
    });
    await m1.api.subscribeStatusEvents();
    await m1.api.subscribeStatusEvents(); // gọi lần 2 bị chặn bởi statusSubscriptionStarted
    expect(subscriber).toHaveBeenCalledTimes(1);

    capturedHandler?.(makeStatus({ statusSeq: 7, activeDeviceId: 'cup-sub' }));
    expect(m1.api.status.value?.activeDeviceId).toBe('cup-sub');

    m1.wrapper.unmount();
    await flushPromises();
    expect(unlistenThrow).toHaveBeenCalledTimes(1);

    // Gọi lại handler sau khi đã unmount -> bị chặn bởi isDisposed
    capturedHandler?.(makeStatus({ statusSeq: 8, activeDeviceId: 'cup-after-unmount' }));
    expect(m1.api.status.value?.activeDeviceId).toBe('cup-sub');

    // 2. Đăng ký bị lỗi -> cho phép thử lại ở lần gọi sau
    const flakySub: CupStatusEventSubscriber = vi
      .fn()
      .mockRejectedValueOnce(new Error('event bus down'))
      .mockResolvedValueOnce(vi.fn());
    const m2 = mountUseCup({
      platform: makePlatform(vi.fn()),
      subscribeStatusEvent: flakySub,
    });
    await m2.api.subscribeStatusEvents();
    await m2.api.subscribeStatusEvents();
    expect(flakySub).toHaveBeenCalledTimes(2);
    m2.wrapper.unmount();

    // 3. Nền tảng web (không phải tauri) & không có custom subscriber -> không đăng ký Tauri event, unmount sạch
    const mWeb = mountUseCup({
      platform: makePlatform(vi.fn(), 'web'),
    });
    await mWeb.api.subscribeStatusEvents();
    mWeb.wrapper.unmount();

    // 4. Race unmount TRƯỚC KHI subscribeStatusEvent resolve -> tự gọi unlisten (kể cả khi unlisten reject)
    let resolveSub!: (unlisten: () => void) => void;
    const raceSub: CupStatusEventSubscriber = vi.fn(
      () =>
        new Promise((res) => {
          resolveSub = res;
        }),
    );
    const mRace = mountUseCup({
      platform: makePlatform(vi.fn()),
      subscribeStatusEvent: raceSub,
    });
    const subPromise = mRace.api.subscribeStatusEvents();
    mRace.wrapper.unmount();
    const lateUnlisten = vi.fn().mockRejectedValue(new Error('late unlisten error'));
    resolveSub(lateUnlisten);
    await subPromise;
    await flushPromises();
    expect(lateUnlisten).toHaveBeenCalledTimes(1);

    // 5. Race unmount khi subscribeStatusEvent trả về null/undefined unlisten
    let resolveNullSub!: (unlisten: () => void) => void;
    const raceNullSub: CupStatusEventSubscriber = vi.fn(
      () =>
        new Promise((res) => {
          resolveNullSub = res;
        }),
    );
    const mRaceNull = mountUseCup({
      platform: makePlatform(vi.fn()),
      subscribeStatusEvent: raceNullSub,
    });
    const subNullPromise = mRaceNull.api.subscribeStatusEvents();
    mRaceNull.wrapper.unmount();
    resolveNullSub(null as unknown as () => void);
    await subNullPromise;
    await flushPromises();
  });
});
