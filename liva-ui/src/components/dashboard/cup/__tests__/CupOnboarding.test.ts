import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import { ref } from 'vue';
import type { IPlatformAdapter } from '../../../../platform/IPlatformAdapter';
import type { CupStatus, PairingTicket } from '../useCup';
import { computeInitialOnboardingStep, diagnoseCupNetwork } from '../cupOnboarding';

const invokeBackendMock = vi.fn();

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => vi.fn()),
}));

const mockPlatform: IPlatformAdapter = {
  platformName: 'tauri',
  getWindowSize: async () => ({ width: 1200, height: 800 }),
  toggleGhostMode: async () => {},
  minimizeToTray: async () => {},
  quitApp: async () => {},
  onGatewayReady: () => {},
  invokeBackend: (...args: Parameters<IPlatformAdapter['invokeBackend']>) =>
    invokeBackendMock(...args),
  hasVaultSecret: async () => false,
  storeVaultSecret: async () => {},
  deleteVaultSecret: async () => {},
};

vi.mock('../../../../platform', () => ({
  detectPlatform: () => mockPlatform,
}));

vi.mock('../../../../composables/useI18n', () => ({
  useI18n: () => ({
    t: (key: string) => key,
    currentLang: ref('vi-VN'),
  }),
}));

import { logger } from '../../../../utils/logger';
import CupView from '../../CupView.vue';
import CupOnboardingWizard from '../CupOnboardingWizard.vue';

const makeStatus = (overrides: Partial<CupStatus> = {}): CupStatus => ({
  enabled: true,
  running: true,
  bindAddr: '192.168.1.42:9443',
  serverFingerprint: '0'.repeat(64),
  connected: false,
  activeDeviceId: null,
  activeDeviceName: null,
  pairingOpen: false,
  pairedDevices: [],
  lastPresence: null,
  startupError: null,
  ...overrides,
});

describe('D26 cupOnboarding diagnostics (C22 Private/Public network policy)', () => {
  it('phân loại chính xác mọi trạng thái mạng C22 và hướng dẫn sửa rõ ràng', () => {
    expect(diagnoseCupNetwork(null).kind).toBe('unknown');
    expect(diagnoseCupNetwork(makeStatus({ enabled: false, running: false })).kind).toBe('disabled');

    // Public Wi-Fi -> chặn (error) + hướng dẫn đổi sang Private trong Windows Settings
    const pub = diagnoseCupNetwork(
      makeStatus({
        running: false,
        bindAddr: null,
        startupError:
          'tìm thấy 1 kết nối mạng nhưng tất cả đều đang ở chế độ Public (không mở cổng LAN). Hãy đổi Wi-Fi nhà sang Private...',
      }),
    );
    expect(pub.kind).toBe('public_network');
    expect(pub.severity).toBe('error');
    expect(pub.canProceed).toBe(false);
    expect(pub.fixSteps.join(' ')).toContain('Private network');

    // UAC cancelled -> hướng dẫn cấp UAC / netsh
    const uac = diagnoseCupNetwork(
      makeStatus({
        running: false,
        startupError: 'Không tạo được quy tắc tường lửa: ERROR_CANCELLED (1223)',
      }),
    );
    expect(uac.kind).toBe('uac_cancelled');
    expect(uac.severity).toBe('error');
    expect(uac.canProceed).toBe(false);
    expect(uac.fixSteps.join(' ')).toContain('UAC');

    // 0.0.0.0 wildcard bị từ chối
    const wc = diagnoseCupNetwork(
      makeStatus({
        running: false,
        startupError: "từ chối bind '0.0.0.0:9443' ở chế độ an toàn Private-only",
      }),
    );
    expect(wc.kind).toBe('wildcard_rejected');
    expect(wc.canProceed).toBe(false);

    // Nhiều card Private
    const amb = diagnoseCupNetwork(
      makeStatus({
        running: false,
        startupError: 'có nhiều giao diện mạng Private đang hoạt động',
      }),
    );
    expect(amb.kind).toBe('ambiguous_private');
    expect(amb.canProceed).toBe(false);

    // Loopback 127.0.0.1 -> cảnh báo (warning) nhưng vẫn cho thử cục bộ
    const lo = diagnoseCupNetwork(makeStatus({ bindAddr: '127.0.0.1:9443' }));
    expect(lo.kind).toBe('loopback_only');
    expect(lo.severity).toBe('warning');
    expect(lo.canProceed).toBe(true);

    // Private LAN RFC1918 -> OK
    const lan = diagnoseCupNetwork(makeStatus({ bindAddr: '192.168.1.42:9443' }));
    expect(lan.kind).toBe('private_lan_ready');
    expect(lan.severity).toBe('ok');
    expect(lan.canProceed).toBe(true);
  });

  it('chọn đúng bước khởi đầu theo trạng thái Cốc hiện tại', () => {
    expect(computeInitialOnboardingStep(null)).toBe(1);
    expect(computeInitialOnboardingStep(makeStatus({ enabled: false, running: false }))).toBe(1);
    expect(
      computeInitialOnboardingStep(
        makeStatus({ running: false, startupError: 'chế độ Public (không mở cổng LAN)' }),
      ),
    ).toBe(2);
    expect(computeInitialOnboardingStep(makeStatus({ pairedDevices: [], connected: false }))).toBe(3);
    expect(computeInitialOnboardingStep(makeStatus({ connected: true }))).toBe(4);
  });
});

describe('D26 CupOnboardingWizard & CupView — luồng 5 bước đầu tiên', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('tự mở wizard cho người dùng lần đầu: Bước 1 báo lỗi khi Cốc tắt và khoá nút tiếp tục', async () => {
    invokeBackendMock.mockResolvedValueOnce(
      makeStatus({ enabled: false, running: false, bindAddr: null }),
    );
    const wrapper = mount(CupView);
    await flushPromises();

    expect(wrapper.find('[data-test="cup-onboarding-wizard"]').exists()).toBe(true);
    expect(wrapper.find('[data-test="wizard-panel-1"]').exists()).toBe(true);
    const step1ErrText = wrapper.get('[data-test="wizard-step1-error"]').text();
    expect(step1ErrText).toContain('cần bản cài mới');
    expect(step1ErrText).not.toContain('LIVA_CUP_ENABLE');
    expect((wrapper.get('[data-test="wizard-next-1"]').element as HTMLButtonElement).disabled).toBe(
      true,
    );
    wrapper.unmount();
  });

  it('Bước 2 hiện lỗi mạng Public (C22) kèm hướng dẫn đổi sang Private và khoá bước 3', async () => {
    invokeBackendMock.mockResolvedValueOnce(
      makeStatus({
        enabled: true,
        running: false,
        bindAddr: null,
        startupError: 'tìm thấy 1 kết nối mạng nhưng tất cả đều đang ở chế độ Public',
      }),
    );
    const wrapper = mount(CupView);
    await flushPromises();

    expect(wrapper.find('[data-test="wizard-panel-2"]').exists()).toBe(true);
    const diag = wrapper.get('[data-test="wizard-network-diag"]');
    expect(diag.attributes('data-network-kind')).toBe('public_network');
    expect(diag.text()).toContain('Public');
    expect(diag.text()).toContain('Private network');
    expect((wrapper.get('[data-test="wizard-next-2"]').element as HTMLButtonElement).disabled).toBe(
      true,
    );
    wrapper.unmount();
  });

  it('Bước 3 tạo mã 6 số & QR trong wizard mà tuyệt đối không ghi mã/QR vào log hay storage', async () => {
    const ticket: PairingTicket = {
      code: '482-915',
      qrUri: 'liva-pair://v1?host=192.168.1.42&port=9443&fp=' + '0'.repeat(64) + '&code=482915',
      expiresInSecs: 120,
      serverFingerprint: '0'.repeat(64),
      bindAddr: '192.168.1.42:9443',
    };

    const consoleSpy = vi.spyOn(console, 'log').mockImplementation(() => {});
    const infoSpy = vi.spyOn(logger, 'info').mockImplementation(() => {});
    const debugSpy = vi.spyOn(logger, 'debug').mockImplementation(() => {});
    const setItemSpy = vi.spyOn(Storage.prototype, 'setItem');

    invokeBackendMock.mockImplementation(async (_cmd: string, args?: { command?: string }) => {
      if (args?.command === 'cup:status') return makeStatus();
      if (args?.command === 'cup:pair_start') return ticket;
      if (args?.command === 'cup:pair_cancel') return { cancelled: true, wasOpen: true };
      return { success: true };
    });

    const wrapper = mount(CupView);
    await flushPromises();

    expect(wrapper.find('[data-test="wizard-panel-3"]').exists()).toBe(true);
    await wrapper.get('[data-test="wizard-pair-start"]').trigger('click');
    await flushPromises();

    expect(wrapper.get('[data-test="wizard-pair-code"]').text()).toBe('482-915');
    expect(wrapper.find('[data-test="wizard-qr-svg"]').exists()).toBe(true);

    // Kiểm soát rò rỉ bí mật (QD-BODYLINK / D14)
    const allLogs = [
      ...consoleSpy.mock.calls,
      ...infoSpy.mock.calls,
      ...debugSpy.mock.calls,
      ...setItemSpy.mock.calls,
    ]
      .map((args) => JSON.stringify(args))
      .join('\n');
    expect(allLogs).not.toContain('482-915');
    expect(allLogs).not.toContain('482915');
    expect(allLogs).not.toContain('liva-pair://');

    // Huỷ mã hoạt động
    await wrapper.get('[data-test="wizard-pair-cancel"]').trigger('click');
    await flushPromises();
    expect(wrapper.find('[data-test="wizard-ticket-box"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it('Bước 4 thử loa (voice:tts_speak) & mic ("Hey Lyra"), xử lý lỗi rõ ràng rồi hoàn tất Bước 5', async () => {
    const connectedStatus = makeStatus({
      connected: true,
      activeDeviceId: 'cup-pi-01',
      activeDeviceName: 'Cốc Bàn Học',
      pairedDevices: [
        {
          deviceId: 'cup-pi-01',
          deviceName: 'Cốc Bàn Học',
          clientCertFingerprint: '1'.repeat(64),
          pairedAtMs: 1764650000000,
        },
      ],
    });

    // 1. Khi Cốc ngoại tuyến -> thử loa & thử mic đều báo lỗi rõ ràng
    const offlineWrapper = mount(CupOnboardingWizard, {
      props: {
        status: makeStatus({
          connected: false,
          pairedDevices: connectedStatus.pairedDevices,
        }),
        loading: false,
        loadError: null,
        actionError: null,
        busyAction: null,
        ticket: null,
        remainingSecs: 0,
      },
    });
    expect(offlineWrapper.find('[data-test="wizard-panel-4"]').exists()).toBe(true);
    await offlineWrapper.get('[data-test="wizard-test-speaker"]').trigger('click');
    await flushPromises();
    expect(offlineWrapper.get('[data-test="wizard-speaker-error"]').text()).toContain('chưa kết nối');
    await offlineWrapper.get('[data-test="wizard-test-mic"]').trigger('click');
    expect(offlineWrapper.get('[data-test="wizard-mic-error"]').text()).toContain('chưa kết nối');
    offlineWrapper.unmount();

    // 2. Khi Cốc trực tuyến -> thử loa lỗi rồi thử lại thành công, xác nhận "Hey Lyra" -> sang Bước 5 -> hoàn tất
    invokeBackendMock
      .mockRejectedValueOnce(new Error('Audio sink busy'))
      .mockResolvedValueOnce({ success: true });

    const wrapper = mount(CupOnboardingWizard, {
      props: {
        status: connectedStatus,
        loading: false,
        loadError: null,
        actionError: null,
        busyAction: null,
        ticket: null,
        remainingSecs: 0,
      },
    });

    // Lần 1 loa lỗi
    await wrapper.get('[data-test="wizard-test-speaker"]').trigger('click');
    await flushPromises();
    expect(wrapper.get('[data-test="wizard-speaker-error"]').text()).toContain('Audio sink busy');

    // Lần 2 loa thành công
    await wrapper.get('[data-test="wizard-test-speaker"]').trigger('click');
    await flushPromises();
    expect(wrapper.find('[data-test="wizard-speaker-ok"]').exists()).toBe(true);

    // Bấm báo sự cố mic -> hiện hướng dẫn sửa XVF3800
    await wrapper.get('[data-test="wizard-mic-trouble"]').trigger('click');
    expect(wrapper.get('[data-test="wizard-mic-error"]').text()).toContain('XVF3800');

    // Kiểm tra lại mic + xác nhận đã nói thử "Hey Lyra"
    await wrapper.get('[data-test="wizard-test-mic"]').trigger('click');
    expect(wrapper.find('[data-test="wizard-mic-ok"]').exists()).toBe(true);
    expect((wrapper.get('[data-test="wizard-next-4"]').element as HTMLButtonElement).disabled).toBe(
      true,
    );

    await wrapper.get('[data-test="wizard-wake-confirm"]').setValue(true);
    expect((wrapper.get('[data-test="wizard-next-4"]').element as HTMLButtonElement).disabled).toBe(
      false,
    );

    // Sang Bước 5: Xong
    await wrapper.get('[data-test="wizard-next-4"]').trigger('click');
    expect(wrapper.find('[data-test="wizard-panel-5"]').exists()).toBe(true);
    expect(wrapper.get('[data-test="wizard-step5-done"]').text()).toContain('Cốc Bàn Học');
    expect(wrapper.get('[data-test="wizard-step5-done"]').text()).toContain('192.168.1.42:9443');

    await wrapper.get('[data-test="wizard-finish"]').trigger('click');
    expect(wrapper.emitted('complete')).toHaveLength(1);
    wrapper.unmount();
  });
});
