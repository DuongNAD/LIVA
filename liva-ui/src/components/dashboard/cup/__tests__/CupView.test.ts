import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { mount, flushPromises } from '@vue/test-utils';
import { ref } from 'vue';
import type { IPlatformAdapter } from '../../../../platform/IPlatformAdapter';
import type { CupStatus, PairingTicket } from '../useCup';

const invokeBackendMock = vi.fn();
const tauriEventHandlers = new Map<string, (ev: { payload: unknown }) => void>();
const unlistenMock = vi.fn();
const listenMock = vi.fn(async (eventName: string, cb: (ev: { payload: unknown }) => void) => {
  tauriEventHandlers.set(eventName, cb);
  return unlistenMock;
});

vi.mock('@tauri-apps/api/event', () => ({
  listen: (...args: Parameters<typeof listenMock>) => listenMock(...args),
}));

const mockPlatform: IPlatformAdapter = {
  platformName: 'tauri',
  getWindowSize: async () => ({ width: 1200, height: 800 }),
  toggleGhostMode: async () => {},
  minimizeToTray: async () => {},
  quitApp: async () => {},
  onGatewayReady: () => {},
  invokeBackend: (...args: Parameters<IPlatformAdapter['invokeBackend']>) => invokeBackendMock(...args),
  hasVaultSecret: async () => false,
  storeVaultSecret: async () => {},
  deleteVaultSecret: async () => {},
};

vi.mock('../../../../platform', () => ({
  detectPlatform: () => mockPlatform,
}));

vi.mock('../../../../composables/useI18n', () => ({
  useI18n: () => ({
    t: (key: string, params?: Record<string, string | number>) => {
      if (!params) return key;
      let out = key;
      for (const [k, v] of Object.entries(params)) {
        out += `:${k}=${v}`;
      }
      return out;
    },
    currentLang: ref('vi-VN'),
  }),
}));

import { logger } from '../../../../utils/logger';
import {
  CUP_STATUS_EVENT,
  deriveCupMicStatus,
  normalizeCupStatus,
  shouldAcceptCupStatusUpdate,
} from '../useCup';
import CupView from '../../CupView.vue';

const makeStatus = (overrides: Partial<CupStatus> = {}): CupStatus => ({
  enabled: true,
  running: true,
  bindAddr: '192.168.1.25:9443',
  serverFingerprint: '0'.repeat(64),
  connected: true,
  activeDeviceId: 'cup-pi-01',
  activeDeviceName: 'Desk Cup Pi',
  pairingOpen: false,
  pairedDevices: [
    {
      deviceId: 'cup-pi-01',
      deviceName: 'Desk Cup Pi',
      clientCertFingerprint: '1'.repeat(64),
      pairedAtMs: 1764650000000,
    },
    {
      deviceId: 'cup-pi-02',
      deviceName: 'Bedroom Cup',
      clientCertFingerprint: '2'.repeat(64),
      pairedAtMs: 1764651000000,
    },
  ],
  lastPresence: { state: 'present', source: 'camera', confidence: 0.95, timestampMs: 1764652000000 },
  startupError: null,
  ...overrides,
});

describe('CupView.vue — trạng thái Cốc, ghép đôi SPAKE2 + QR, gỡ thiết bị & bất biến bảo mật', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    tauriEventHandlers.clear();
    vi.useFakeTimers();
    localStorage.clear();
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('hiển thị trạng thái tắt và khoá nút ghép đôi khi server Body Link tắt', async () => {
    invokeBackendMock.mockResolvedValueOnce(
      makeStatus({ enabled: false, running: false, connected: false, pairedDevices: [], lastPresence: null }),
    );
    const wrapper = mount(CupView);
    await flushPromises();

    expect(wrapper.get('[data-test="cup-status-badge"]').text()).toBe('cup_state_disabled');
    expect(wrapper.find('[data-test="cup-disabled-hint"]').exists()).toBe(true);
    expect((wrapper.get('[data-test="cup-pair-start"]').element as HTMLButtonElement).disabled).toBe(true);
    expect(wrapper.find('[data-test="cup-devices-empty"]').exists()).toBe(true);
    wrapper.unmount();
  });

  it('hiển thị startupError trong alert và phục hồi sau khi thử lại lỗi tải cup:status', async () => {
    invokeBackendMock.mockRejectedValueOnce(new Error('principal TauriWidget is not authorized'));
    const wrapper = mount(CupView);
    await flushPromises();

    expect(wrapper.get('[data-test="cup-error"]').text()).toContain('TauriWidget');

    invokeBackendMock.mockResolvedValueOnce(
      makeStatus({ running: false, connected: false, startupError: 'Port 9443 already in use' }),
    );
    await wrapper.get('[data-test="cup-retry"]').trigger('click');
    await flushPromises();

    expect(wrapper.get('[data-test="cup-status-badge"]').text()).toBe('cup_state_error');
    expect(wrapper.get('[data-test="cup-startup-error"]').text()).toContain('Port 9443 already in use');
    expect((wrapper.get('[data-test="cup-pair-start"]').element as HTMLButtonElement).disabled).toBe(true);
    wrapper.unmount();
  });

  it('bắt đầu ghép đôi hiện mã 6 số + QR SVG + đếm ngược 120s tự xoá khi hết hạn và hỗ trợ huỷ', async () => {
    const mockFp = '0'.repeat(64);
    const ticket: PairingTicket = {
      code: '739-204',
      qrUri: `liva-pair://v1?host=192.168.1.25&port=9443&fp=${mockFp}&code=739-204`,
      expiresInSecs: 120,
      serverFingerprint: mockFp,
      bindAddr: '192.168.1.25:9443',
    };

    invokeBackendMock
      .mockResolvedValueOnce(makeStatus())
      .mockResolvedValueOnce(ticket)
      .mockResolvedValueOnce({ cancelled: true, wasOpen: true })
      .mockResolvedValueOnce(ticket);

    // Bảo mật: rình toàn bộ console, logger, localStorage, sessionStorage
    const consoleSpies = [
      vi.spyOn(console, 'log').mockImplementation(() => {}),
      vi.spyOn(console, 'info').mockImplementation(() => {}),
      vi.spyOn(console, 'warn').mockImplementation(() => {}),
      vi.spyOn(console, 'error').mockImplementation(() => {}),
      vi.spyOn(console, 'debug').mockImplementation(() => {}),
    ];
    const loggerSpies = [
      vi.spyOn(logger, 'info').mockImplementation(() => {}),
      vi.spyOn(logger, 'warn').mockImplementation(() => {}),
      vi.spyOn(logger, 'error').mockImplementation(() => {}),
      vi.spyOn(logger, 'debug').mockImplementation(() => {}),
    ];
    const storageSpy = vi.spyOn(Storage.prototype, 'setItem');

    try {
      const wrapper = mount(CupView);
      await flushPromises();

      expect(wrapper.get('[data-test="cup-status-badge"]').text()).toBe('cup_state_connected');
      expect(wrapper.get('[data-test="cup-active-device"]').text()).toContain('Desk Cup Pi');
      expect(wrapper.get('[data-test="cup-presence"]').text()).toContain('present');

      // Nhập host LAN tuỳ chọn và bấm ghép đôi
      await wrapper.get('[data-test="cup-host-input"]').setValue(' 192.168.1.25 ');
      await wrapper.get('[data-test="cup-pair-start"]').trigger('click');
      await flushPromises();

      expect(invokeBackendMock).toHaveBeenCalledWith('native_ipc_call', {
        command: 'cup:pair_start',
        payload: { host: '192.168.1.25' },
      });
      expect(wrapper.get('[data-test="cup-pair-code"]').text()).toBe('739-204');
      expect(wrapper.get('[data-test="cup-qr-svg"] path').attributes('d')).toMatch(/^M\d+,\d+/);
      expect(wrapper.get('[data-test="cup-countdown"]').text()).toContain('02:00');

      // Trôi 5 giây -> còn 01:55
      await vi.advanceTimersByTimeAsync(5000);
      expect(wrapper.get('[data-test="cup-countdown"]').text()).toContain('01:55');

      // Huỷ ghép đôi -> gọi cup:pair_cancel và xoá vé
      await wrapper.get('[data-test="cup-pair-cancel"]').trigger('click');
      await flushPromises();
      expect(invokeBackendMock).toHaveBeenCalledWith('native_ipc_call', {
        command: 'cup:pair_cancel',
        payload: {},
      });
      expect(wrapper.find('[data-test="cup-ticket-panel"]').exists()).toBe(false);

      // Mở lại và để hết TTL 120s -> tự xoá vé khỏi bộ nhớ/DOM
      await wrapper.get('[data-test="cup-pair-start"]').trigger('click');
      await flushPromises();
      expect(wrapper.find('[data-test="cup-ticket-panel"]').exists()).toBe(true);
      await vi.advanceTimersByTimeAsync(120000);
      expect(wrapper.find('[data-test="cup-ticket-panel"]').exists()).toBe(false);

      // Bất biến bảo mật: KHÔNG rò code hoặc qrUri ra console, logger hay storage
      const allLogged = [
        ...consoleSpies.flatMap((s) => s.mock.calls),
        ...loggerSpies.flatMap((s) => s.mock.calls),
        ...storageSpy.mock.calls,
      ]
        .map((call) => JSON.stringify(call))
        .join('\n');
      expect(allLogged).not.toContain('739-204');
      expect(allLogged).not.toContain('liva-pair://');

      wrapper.unmount();
    } finally {
      consoleSpies.forEach((s) => s.mockRestore());
      loggerSpies.forEach((s) => s.mockRestore());
      storageSpy.mockRestore();
    }
  });

  it('gỡ từng thiết bị ngay lập tức, còn gỡ tất cả bắt buộc xác nhận trước khi gửi cup:unpair { all: true }', async () => {
    invokeBackendMock
      .mockResolvedValueOnce(makeStatus())
      .mockResolvedValueOnce({ unpaired: true, removedDeviceIds: ['cup-pi-02'], disconnectedActive: false })
      .mockResolvedValueOnce(makeStatus({ pairedDevices: [makeStatus().pairedDevices[0]] }))
      .mockResolvedValueOnce({ unpaired: true, removedDeviceIds: ['cup-pi-01'], disconnectedActive: true })
      .mockResolvedValueOnce(makeStatus({ connected: false, activeDeviceId: null, activeDeviceName: null, pairedDevices: [] }));

    const wrapper = mount(CupView);
    await flushPromises();

    expect(wrapper.findAll('[data-test="cup-device-row"]')).toHaveLength(2);
    expect(wrapper.findAll('[data-test="cup-device-active-badge"]')).toHaveLength(1);

    // Gỡ 1 thiết bị
    await wrapper.get('[data-test="cup-unpair-cup-pi-02"]').trigger('click');
    await flushPromises();
    expect(invokeBackendMock).toHaveBeenCalledWith('native_ipc_call', {
      command: 'cup:unpair',
      payload: { deviceId: 'cup-pi-02' },
    });
    expect(wrapper.findAll('[data-test="cup-device-row"]')).toHaveLength(1);

    // Bấm "Gỡ tất cả" -> mới chỉ mở thanh xác nhận, CHƯA gọi IPC
    const callsBefore = invokeBackendMock.mock.calls.length;
    await wrapper.get('[data-test="cup-unpair-all"]').trigger('click');
    expect(wrapper.find('[data-test="cup-unpair-all-confirm"]').exists()).toBe(true);
    expect(invokeBackendMock.mock.calls.length).toBe(callsBefore);

    // Bấm Huỷ xác nhận -> không gọi IPC
    await wrapper.get('[data-test="cup-unpair-all-confirm-no"]').trigger('click');
    expect(wrapper.find('[data-test="cup-unpair-all-confirm"]').exists()).toBe(false);
    expect(invokeBackendMock.mock.calls.length).toBe(callsBefore);

    // Bấm lại rồi Xác nhận -> gọi cup:unpair { all: true }
    await wrapper.get('[data-test="cup-unpair-all"]').trigger('click');
    await wrapper.get('[data-test="cup-unpair-all-confirm-yes"]').trigger('click');
    await flushPromises();
    expect(invokeBackendMock).toHaveBeenCalledWith('native_ipc_call', {
      command: 'cup:unpair',
      payload: { all: true },
    });
    expect(wrapper.find('[data-test="cup-devices-empty"]').exists()).toBe(true);

    wrapper.unmount();
  });

  it('D48: hiển thị đủ 3 trạng thái micro (đang nghe / đang tắt mic / không rõ) và tuyệt đối không có nút bật mic từ xa', async () => {
    // 1. Cốc đời cũ hoặc chưa gửi 0x22 (micMuted: null) -> PHẢI là 'unknown' (không suy thành 'listening')
    invokeBackendMock.mockResolvedValueOnce(
      makeStatus({ connected: true, micMuted: null, micMuteSeq: null, statusSeq: 1 }),
    );
    const wrapper = mount(CupView);
    await flushPromises();

    // Đăng ký lắng nghe sự kiện `cup:status` trước khi hoàn tất bootstrap
    expect(listenMock).toHaveBeenCalledWith(CUP_STATUS_EVENT, expect.any(Function));
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('unknown');
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').text()).toContain('cup_mic_unknown');
    expect(wrapper.get('[data-test="cup-mic-status-hint"]').text()).toBe('cup_mic_unknown_legacy_hint');
    expect(wrapper.find('[data-test="cup-mic-muted-banner"]').exists()).toBe(false);

    const emitCupStatus = tauriEventHandlers.get(CUP_STATUS_EVENT);
    expect(emitCupStatus).toBeDefined();

    // 2. Nhận sự kiện đang nghe (micMuted: false, micMuteSeq: 1, statusSeq: 2)
    emitCupStatus!({
      payload: makeStatus({ connected: true, micMuted: false, micMuteSeq: 1, statusSeq: 2 }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('listening');
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').text()).toContain('cup_mic_listening');
    expect(wrapper.find('[data-test="cup-mic-muted-banner"]').exists()).toBe(false);

    // 3. Nhận sự kiện nút đế tắt mic (micMuted: true, micMuteSeq: 2, statusSeq: 3) -> hiện rõ biểu ngữ + biểu tượng
    emitCupStatus!({
      payload: makeStatus({ connected: true, micMuted: true, micMuteSeq: 2, statusSeq: 3 }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').text()).toContain('cup_mic_muted');
    expect(wrapper.find('[data-test="cup-mic-muted-banner"]').exists()).toBe(true);
    expect(wrapper.get('[data-test="cup-mic-muted-banner"]').text()).toContain('cup_mic_muted_banner_title');

    // Bất biến bảo mật (QD-BODYLINK-MUTED #2): KHÔNG có bất kỳ nút bật/tắt mic nào trên Dashboard
    const buttonTexts = wrapper.findAll('button').map((b) => `${b.attributes('data-test') ?? ''} ${b.text()}`).join('\n');
    expect(buttonTexts.toLowerCase()).not.toContain('unmute');
    expect(buttonTexts.toLowerCase()).not.toContain('mute');

    // 4. Ngắt kết nối -> quay về 'unknown' với gợi ý chưa kết nối
    emitCupStatus!({
      payload: makeStatus({
        connected: false,
        activeDeviceId: null,
        activeDeviceName: null,
        micMuted: null,
        micMuteSeq: null,
        statusSeq: 4,
      }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('unknown');
    expect(wrapper.get('[data-test="cup-mic-status-hint"]').text()).toBe('cup_mic_unknown_disconnected_hint');
    expect(wrapper.find('[data-test="cup-mic-muted-banner"]').exists()).toBe(false);

    wrapper.unmount();
    await flushPromises();
    expect(unlistenMock).toHaveBeenCalledTimes(1);
  });

  it('D48: bỏ qua tin có statusSeq hoặc micMuteSeq cũ đến trễ (kể cả đua RPC/event) và nhận đúng khi nối lại', async () => {
    invokeBackendMock.mockResolvedValueOnce(
      makeStatus({ connected: true, micMuted: true, micMuteSeq: 5, statusSeq: 20 }),
    );
    const wrapper = mount(CupView);
    await flushPromises();

    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');
    const emitCupStatus = tauriEventHandlers.get(CUP_STATUS_EVENT)!;

    // 1. Sự kiện có statusSeq cũ (15 < 20) & micMuteSeq cũ (3 < 5) tới trễ -> PHẢI BỊ BỎ
    emitCupStatus({
      payload: makeStatus({ connected: true, micMuted: false, micMuteSeq: 3, statusSeq: 15 }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');
    expect(wrapper.find('[data-test="cup-mic-muted-banner"]').exists()).toBe(true);

    // 2. Sự kiện cùng thiết bị, cùng statusSeq (20) nhưng micMuteSeq tụt lùi (4 < 5) -> PHẢI BỊ BỎ
    emitCupStatus({
      payload: makeStatus({ connected: true, micMuted: false, micMuteSeq: 4, statusSeq: 20 }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');

    // 3. Sự kiện statusSeq = 0 sau khi đã có seq > 0 -> PHẢI BỊ BỎ
    emitCupStatus({
      payload: makeStatus({ connected: false, micMuted: null, micMuteSeq: null, statusSeq: 0 }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');

    // 4. Sự kiện trùng đúng seq hiện hành -> bỏ qua an toàn
    emitCupStatus({
      payload: makeStatus({ connected: true, micMuted: true, micMuteSeq: 5, statusSeq: 20 }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');

    // 5. RPC làm mới trả ảnh chụp cũ hơn (statusSeq 19 < 20) -> PHẢI BỊ BỎ
    invokeBackendMock.mockResolvedValueOnce(
      makeStatus({ connected: true, micMuted: false, micMuteSeq: 2, statusSeq: 19 }),
    );
    await wrapper.get('[data-test="cup-refresh"]').trigger('click');
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');

    // 6. Sự kiện mới hợp lệ (micMuted: false, micMuteSeq: 6, statusSeq: 22) -> ĐƯỢC CHẤP NHẬN
    emitCupStatus({
      payload: makeStatus({ connected: true, micMuted: false, micMuteSeq: 6, statusSeq: 22 }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('listening');

    // 7. Ngắt kết nối (statusSeq: 23) rồi cầu nối khởi động lại nối lại từ micMuteSeq: 1 (statusSeq: 24) -> ĐƯỢC CHẤP NHẬN
    emitCupStatus({
      payload: makeStatus({ connected: false, activeDeviceId: null, micMuted: null, micMuteSeq: null, statusSeq: 23 }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('unknown');

    emitCupStatus({
      payload: makeStatus({ connected: true, micMuted: true, micMuteSeq: 1, statusSeq: 24 }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');

    wrapper.unmount();
  });

  it('D48: hồi quy Lagged/onActivated — cùng activeDeviceId nối lại bỏ qua connected:false vẫn reset lastMicMuteSeq', async () => {
    invokeBackendMock.mockResolvedValueOnce(
      makeStatus({ connected: true, activeDeviceId: 'cup-pi-01', micMuted: true, micMuteSeq: 5, statusSeq: 20 }),
    );
    const wrapper = mount(CupView);
    await flushPromises();

    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');
    const emitCupStatus = tauriEventHandlers.get(CUP_STATUS_EVENT)!;

    // 1. Bỏ lỡ statusSeq=21 (connected:false) do Lagged; nhận thẳng statusSeq=22 (phiên TLS mới, micMuted:null)
    emitCupStatus({
      payload: makeStatus({
        connected: true,
        activeDeviceId: 'cup-pi-01',
        micMuted: null,
        micMuteSeq: null,
        statusSeq: 22,
      }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('unknown');

    // 2. Phiên mới phát micMuteSeq=1 (< 5 của phiên cũ) ở statusSeq=23 -> PHẢI ĐƯỢC CHẤP NHẬN
    emitCupStatus({
      payload: makeStatus({
        connected: true,
        activeDeviceId: 'cup-pi-01',
        micMuted: false,
        micMuteSeq: 1,
        statusSeq: 23,
      }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('listening');

    // 3. Kéo lên micMuteSeq=5 ở statusSeq=25, rồi nhảy thẳng sang phiên mới qua RPC onActivated/refresh
    //    (bỏ qua cả connected:false lẫn micMuted:null): statusSeq=28, micMuteSeq=1 -> PHẢI ĐƯỢC CHẤP NHẬN
    emitCupStatus({
      payload: makeStatus({
        connected: true,
        activeDeviceId: 'cup-pi-01',
        micMuted: false,
        micMuteSeq: 5,
        statusSeq: 25,
      }),
    });
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('listening');

    invokeBackendMock.mockResolvedValueOnce(
      makeStatus({
        connected: true,
        activeDeviceId: 'cup-pi-01',
        micMuted: true,
        micMuteSeq: 1,
        statusSeq: 28,
      }),
    );
    await wrapper.get('[data-test="cup-refresh"]').trigger('click');
    await flushPromises();
    expect(wrapper.get('[data-test="cup-mic-status-badge"]').attributes('data-mic-state')).toBe('muted');

    wrapper.unmount();
  });

  it('D48: hàm thuần deriveCupMicStatus, normalizeCupStatus và shouldAcceptCupStatusUpdate xử lý đúng các biên', () => {
    expect(deriveCupMicStatus(null)).toBe('unknown');
    expect(deriveCupMicStatus(makeStatus({ connected: false, micMuted: false }))).toBe('unknown');
    expect(deriveCupMicStatus(makeStatus({ connected: true, micMuted: undefined }))).toBe('unknown');
    expect(deriveCupMicStatus(makeStatus({ connected: true, micMuted: null }))).toBe('unknown');
    expect(deriveCupMicStatus(makeStatus({ connected: true, micMuted: true }))).toBe('muted');
    expect(deriveCupMicStatus(makeStatus({ connected: true, micMuted: false }))).toBe('listening');

    expect(normalizeCupStatus(null)).toBeNull();
    expect(normalizeCupStatus({ foo: 'bar' })).toBeNull();
    const norm = normalizeCupStatus({
      enabled: true,
      running: true,
      connected: true,
      micMuted: 'true', // sai kiểu -> rơi về null (không rõ)
      micMuteSeq: 0, // < 1 -> rơi về null
      statusSeq: -3, // < 0 -> rơi về 0
    });
    expect(norm?.micMuted).toBeNull();
    expect(norm?.micMuteSeq).toBeNull();
    expect(norm?.statusSeq).toBe(0);

    const curr = makeStatus({ connected: true, micMuted: true, micMuteSeq: 5, statusSeq: 10 });
    expect(
      shouldAcceptCupStatusUpdate(
        curr,
        makeStatus({ connected: true, micMuted: null, micMuteSeq: null, statusSeq: 10 }),
        { lastStatusSeq: 10, lastMicMuteSeq: 5 },
        'event',
      ),
    ).toBe(false);
    // Dòng cũ không có statusSeq (=0): vẫn chặn micMuteSeq tụt lùi hoặc rơi về null
    expect(
      shouldAcceptCupStatusUpdate(
        makeStatus({ connected: true, micMuted: true, micMuteSeq: 5, statusSeq: 0 }),
        makeStatus({ connected: true, micMuted: false, micMuteSeq: 4, statusSeq: 0 }),
        { lastStatusSeq: 0, lastMicMuteSeq: 5 },
        'rpc',
      ),
    ).toBe(false);
    // Khi statusSeq tăng (11 > 10), chấp nhận cả micMuteSeq=null lẫn micMuteSeq=1 (phiên TLS mới bị Lagged)
    expect(
      shouldAcceptCupStatusUpdate(
        curr,
        makeStatus({ connected: true, micMuted: null, micMuteSeq: null, statusSeq: 11 }),
        { lastStatusSeq: 10, lastMicMuteSeq: 5 },
        'event',
      ),
    ).toBe(true);
    expect(
      shouldAcceptCupStatusUpdate(
        curr,
        makeStatus({ connected: true, micMuted: false, micMuteSeq: 1, statusSeq: 12 }),
        { lastStatusSeq: 10, lastMicMuteSeq: 5 },
        'event',
      ),
    ).toBe(true);
  });
});
