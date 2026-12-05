import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { mount, flushPromises } from '@vue/test-utils';
import { ref } from 'vue';
import type { IPlatformAdapter } from '../../../../platform/IPlatformAdapter';
import type { CupStatus, PairingTicket } from '../useCup';

const invokeBackendMock = vi.fn();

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
});
