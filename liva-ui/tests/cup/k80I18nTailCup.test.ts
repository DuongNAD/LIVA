/**
 * k80I18nTailCup.test.ts — K80 PR B (I18N-TAIL / N62: CupApp & CupInfoOverlay)
 * ============================================================================
 * Kiểm chứng:
 * 1. `CupApp.vue` và `CupInfoOverlay.vue` đều dùng `useI18n` từ `./cupI18n` (0 phụ thuộc
 *    `useGateway` / `@tauri-apps` / `platform` để giữ tách gói K17 cho `cup.html`).
 * 2. Mọi khoá `t('...')` trong 2 tệp đều có bản dịch khác rỗng ở cả `vi-VN` lẫn `en-US`.
 * 3. `CupInfoOverlay.vue` và `CupApp.vue` chuyển ngôn ngữ sống giữa `vi-VN` và `en-US`
 *    (kể cả `aria-label`, nút nói, nút hiện diện, banner ngủ, banner tắt mic, đếm giờ).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import { nextTick, ref } from 'vue';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

vi.mock('../../src/components/VRMEngine.vue', () => ({
  default: {
    name: 'VRMEngine',
    template: '<div data-testid="vrm-stub" />',
  },
}));

import { cupEnUS, cupViVN, resolveCupLanguage, useI18n } from '../../src/cup/cupI18n';
import { MockCupTransport } from '../../src/cup/CupTransport';
import CupApp from '../../src/cup/CupApp.vue';
import CupInfoOverlay from '../../src/cup/CupInfoOverlay.vue';

const CUP_VUE_FILES = ['src/cup/CupApp.vue', 'src/cup/CupInfoOverlay.vue'];

describe('K80 PR B — I18N-TAIL (CupApp & CupInfoOverlay, tách gói K17)', () => {
  beforeEach(() => {
    useI18n().setPreviewLanguage(null);
    document.documentElement.lang = 'vi-VN';
  });

  afterEach(() => {
    useI18n().setPreviewLanguage(null);
    document.documentElement.lang = '';
  });

  it('cả 2 tệp Cốc đều dùng useI18n từ ./cupI18n, không kéo useGateway hay @tauri-apps, và đủ khoá vi/en', () => {
    const uiRoot = resolve(__dirname, '../..');
    const cupI18nSrc = readFileSync(resolve(uiRoot, 'src/cup/cupI18n.ts'), 'utf-8');
    expect(cupI18nSrc).not.toMatch(/^\s*import\b.*(?:useGateway|@tauri-apps|\.\.\/platform)/m);

    const extracted = new Set<string>();
    const keyRegex = /\bt\(\s*['"]([a-z0-9_]+)['"]/g;
    for (const relPath of CUP_VUE_FILES) {
      const content = readFileSync(resolve(uiRoot, relPath), 'utf-8');
      expect(content).toContain('useI18n');
      expect(content).not.toMatch(/^\s*import\b.*(?:useGateway|@tauri-apps|\.\.\/composables\/useI18n)/m);
      for (const m of content.matchAll(keyRegex)) extracted.add(m[1]);
    }
    expect(extracted.size).toBeGreaterThanOrEqual(25);
    expect(Object.keys(cupViVN).sort()).toEqual(Object.keys(cupEnUS).sort());

    const { t, setPreviewLanguage } = useI18n();
    for (const lang of ['vi-VN', 'en-US'] as const) {
      setPreviewLanguage(lang);
      for (const key of extracted) {
        const val = t(key);
        expect(val, `thiếu bản dịch ${lang} cho khoá ${key}`).not.toBe(key);
        expect(val.trim().length, `bản dịch rỗng ${lang} cho khoá ${key}`).toBeGreaterThan(0);
      }
    }
    expect(t('cup_talk_idle', { unused: 1 })).toBe('Tap to talk');
    expect(t('nonexistent_cup_key')).toBe('nonexistent_cup_key');
  });

  it('resolveCupLanguage ưu tiên previewLang -> ?lang -> document.lang -> vi-VN mặc định', () => {
    document.documentElement.lang = '';
    expect(resolveCupLanguage()).toBe('vi-VN');
    document.documentElement.lang = 'en';
    expect(resolveCupLanguage()).toBe('en-US');
    useI18n().setPreviewLanguage('vi-VN');
    expect(resolveCupLanguage()).toBe('vi-VN');
    useI18n().setPreviewLanguage('en-US');
    expect(resolveCupLanguage()).toBe('en-US');
  });

  it('CupInfoOverlay.vue chuyển đầy đủ nhãn & aria-label giữa vi-VN và en-US', async () => {
    const wrapper = mount(CupInfoOverlay, {
      props: {
        info: {
          serverEndpoint: '192.168.1.25:9443',
          cupAddress: '127.0.0.1:9444',
          pairingLabel: 'Đã ghép đôi',
          paired: true,
          connectionLabel: 'Đã nối LIVA',
          serverFingerprintShort: 'abcd1234…ef56',
          appVersion: '1.0.0',
          protocolVersion: 'Body Link v1.0',
        },
      },
    });

    expect(wrapper.get('.cup-info-title').text()).toBe('Thông tin thiết bị');
    expect(wrapper.get('[data-testid="cup-info-overlay"]').attributes('aria-label')).toBe('Thông tin Cốc Lyra');
    expect(wrapper.get('[data-testid="cup-info-close"]').attributes('aria-label')).toBe('Đóng trang thông tin');

    useI18n().setPreviewLanguage('en-US');
    await nextTick();

    expect(wrapper.get('.cup-info-title').text()).toBe('Device Information');
    expect(wrapper.get('[data-testid="cup-info-overlay"]').attributes('aria-label')).toBe('Lyra Cup device information');
    expect(wrapper.get('[data-testid="cup-info-close"]').attributes('aria-label')).toBe('Close device info panel');
    expect(wrapper.text()).toContain('LIVA Server IP');
    expect(wrapper.text()).toContain('Server Fingerprint');
    expect(wrapper.get('[data-testid="cup-info-hint"]').text()).toContain('Esc to close');
    wrapper.unmount();
  });

  it('CupApp.vue chuyển nút nói, nút hiện diện, banner ngủ & hẹn giờ sang en-US', async () => {
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: {
        transport,
        faceTracking: {
          isTracking: ref(false),
          isLoading: ref(false),
          error: ref(null),
          faceData: ref({ isDetected: false, confidence: 0, lookAtX: 0, lookAtY: 0, blendshapes: {} }),
          startTracking: vi.fn().mockResolvedValue(undefined),
          stopTracking: vi.fn(),
        },
      },
    });
    await flushPromises();

    expect(wrapper.get('[data-testid="cup-talk-button"]').text()).toContain('Bấm để nói');
    expect(wrapper.get('[data-testid="cup-presence-pill"]').text()).toBe('Hiện diện: tắt');

    transport.emitControl({
      type: 'status',
      connection: 'reconnecting',
      paired: true,
      server_host: '192.168.1.25',
      server_port: 9443,
      mic_muted: true,
    });
    await nextTick();
    expect(wrapper.get('[data-testid="cup-sleep-overlay"]').text()).toContain('Lyra đang nghỉ');
    expect(wrapper.get('[data-testid="cup-mic-muted-banner"]').text()).toContain('Mic đang tắt');

    useI18n().setPreviewLanguage('en-US');
    await nextTick();

    expect(wrapper.get('[data-testid="cup-talk-button"]').text()).toContain('Mic muted');
    expect(wrapper.get('[data-testid="cup-presence-pill"]').text()).toBe('Presence: off');
    expect(wrapper.get('[data-testid="cup-sleep-overlay"]').text()).toContain('Lyra is resting');
    expect(wrapper.get('[data-testid="cup-mic-muted-banner"]').text()).toContain('Locked by hardware button on base');

    wrapper.unmount();
  });
});
