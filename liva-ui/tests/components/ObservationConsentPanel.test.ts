/**
 * ObservationConsentPanel.test.ts — U20 PR 3/3 privacy panel unit tests.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { mount } from '@vue/test-utils';
import { ref, nextTick } from 'vue';
import type { ObservationConsentState } from '../../src/composables/useGateway';

const consentRef = ref<ObservationConsentState>({
  granted: false,
  active: false,
  updatedAt: null,
  pausedReason: null,
  rows: 0,
  totalBytes: 0,
  lastPurgedRows: null,
});
const sendMsgSpy = vi.fn();

vi.mock('../../src/composables/useGateway', () => ({
  useGateway: () => ({
    observationConsent: consentRef,
    sendMsg: sendMsgSpy,
  }),
}));

vi.mock('../../src/composables/useI18n', () => ({
  useI18n: () => ({
    currentLang: ref('vi-VN'),
  }),
}));

import ObservationConsentPanel from '../../src/components/dashboard/ObservationConsentPanel.vue';

describe('ObservationConsentPanel.vue (U20 PR 3/3)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    consentRef.value = {
      granted: false,
      active: false,
      updatedAt: null,
      pausedReason: null,
      rows: 0,
      totalBytes: 0,
      lastPurgedRows: null,
    };
  });

  it('mặc định fail-closed (ĐANG TẮT), gọi consent:stats lúc mount và khoá nút xoá khi 0 bản ghi', () => {
    const w = mount(ObservationConsentPanel);
    expect(sendMsgSpy).toHaveBeenCalledWith('consent:stats');
    expect(w.get('[data-testid="u20-consent-status"]').text()).toContain('ĐANG TẮT');
    expect(w.get('[data-testid="u20-live-indicator"]').text()).toContain('Không có gì đang được ghi');
    expect(w.get('[data-testid="u20-purge-btn"]').attributes('disabled')).toBeDefined();
  });

  it('bấm Cho phép gửi consent:grant; khi active=true hiện Đang ghi, dung lượng thật và mở nút xoá lịch sử', async () => {
    const w = mount(ObservationConsentPanel);
    await w.get('[data-testid="u20-grant-btn"]').trigger('click');
    expect(sendMsgSpy).toHaveBeenCalledWith('consent:grant');

    consentRef.value = {
      granted: true,
      active: true,
      updatedAt: 1700000000,
      pausedReason: null,
      rows: 42,
      totalBytes: 81920,
      lastPurgedRows: null,
    };
    await nextTick();

    expect(w.get('[data-testid="u20-consent-status"]').text()).toContain('ĐÃ CHO PHÉP');
    expect(w.get('[data-testid="u20-live-indicator"]').text()).toContain('Đang ghi');
    expect(w.get('[data-testid="u20-storage-stats"]').text()).toContain('42');
    expect(w.get('[data-testid="u20-storage-stats"]').text()).toContain('80.0 KB');
    expect(w.get('[data-testid="u20-purge-btn"]').attributes('disabled')).toBeUndefined();

    await w.get('[data-testid="u20-purge-btn"]').trigger('click');
    expect(sendMsgSpy).toHaveBeenCalledWith('consent:purge');

    consentRef.value = {
      ...consentRef.value,
      rows: 0,
      totalBytes: 0,
      lastPurgedRows: 42,
    };
    await nextTick();
    expect(w.get('[data-testid="u20-purged-notice"]').text()).toContain('42');
  });

  it('hiện trạng thái tạm dừng khi pausedReason=game_mode và bấm Thu hồi gửi consent:revoke', async () => {
    consentRef.value = {
      granted: true,
      active: false,
      updatedAt: 1700000100,
      pausedReason: 'game_mode',
      rows: 5,
      totalBytes: 4096,
      lastPurgedRows: null,
    };
    const w = mount(ObservationConsentPanel);
    expect(w.get('[data-testid="u20-live-indicator"]').text()).toContain('Đang tạm dừng');
    expect(w.get('[data-testid="u20-live-indicator"]').text()).not.toContain('Đang ghi');

    await w.get('[data-testid="u20-revoke-btn"]').trigger('click');
    expect(sendMsgSpy).toHaveBeenCalledWith('consent:revoke');
  });

  it('không văng lỗi khi observationConsent thiếu trường thống kê (mock cũ / lõi cũ)', () => {
    consentRef.value = {
      granted: false,
      active: false,
      updatedAt: null,
    } as unknown as ObservationConsentState;
    const w = mount(ObservationConsentPanel);
    expect(w.get('[data-testid="u20-storage-stats"]').text()).toContain('—');
    expect(w.find('[data-testid="u20-purged-notice"]').exists()).toBe(false);
    expect(w.find('[data-testid="u20-disk-warning"]').exists()).toBe(false);
    expect((w.get('[data-testid="u20-purge-btn"]').element as HTMLButtonElement).disabled).toBe(true);
  });

  it('hiển thị cảnh báo rõ ràng khi thu hồi không ghi đè được tệp consent trên đĩa (diskWarning)', async () => {
    consentRef.value = {
      granted: false,
      active: false,
      updatedAt: 1700000200,
      pausedReason: null,
      diskWarning: 'tệp consent.json đang ở chế độ chỉ-đọc',
      rows: 0,
      totalBytes: 0,
      lastPurgedRows: 2,
    };
    const w = mount(ObservationConsentPanel);
    const warn = w.get('[data-testid="u20-disk-warning"]');
    expect(warn.text()).toContain('tệp consent.json đang ở chế độ chỉ-đọc');

    consentRef.value = { ...consentRef.value, diskWarning: null };
    await nextTick();
    expect(w.find('[data-testid="u20-disk-warning"]').exists()).toBe(false);
  });
});
