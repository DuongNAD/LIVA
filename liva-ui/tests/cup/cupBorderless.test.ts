import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { defineComponent, h, nextTick } from 'vue';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  CUP_UI_MODE_QUERY_PARAM,
  isCupStatusBarVisible,
  resolveCupUiMode,
} from '../../src/cup/cupBorderless';
import { MockCupTransport } from '../../src/cup/CupTransport';
import CupApp from '../../src/cup/CupApp.vue';

vi.mock('../../src/composables/useSpeakerPlayback', () => ({
  useSpeakerPlayback: () => ({
    flush: vi.fn(),
    stop: vi.fn(),
    close: vi.fn(),
    enqueueSpeakerPayload: vi.fn().mockResolvedValue(undefined),
    getContext: vi.fn(() => null),
    getAnalyser: vi.fn(() => null),
  }),
}));

const VRMEngineStub = defineComponent({
  name: 'VRMEngine',
  props: ['modelConfig', 'fullScreen', 'screenPos', 'avatarScale', 'renderProfile'],
  setup() {
    return () => h('div', { 'data-testid': 'cup-vrm-engine' });
  },
});

const CUP_APP_SOURCE = readFileSync(resolve(__dirname, '../../src/cup/CupApp.vue'), 'utf8');

async function flushUi(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
  await nextTick();
}

describe('cupBorderless — chọn chế độ giao diện', () => {
  it('hồ sơ pi mặc định không viền, hồ sơ desktop giữ đủ giao diện', () => {
    expect(CUP_UI_MODE_QUERY_PARAM).toBe('ui');
    expect(resolveCupUiMode({ profile: 'pi', search: '' })).toBe('borderless');
    expect(resolveCupUiMode({ profile: 'default', search: '' })).toBe('full');
    expect(resolveCupUiMode({ profile: 'pi', search: null })).toBe('borderless');
  });

  it('tham số ?ui= trên URL thắng hồ sơ, không phân biệt hoa thường', () => {
    expect(resolveCupUiMode({ profile: 'pi', search: '?ui=full' })).toBe('full');
    expect(resolveCupUiMode({ profile: 'default', search: '?profile=default&ui=borderless' })).toBe('borderless');
    expect(resolveCupUiMode({ profile: 'pi', search: '?ui=FULL' })).toBe('full');
    expect(resolveCupUiMode({ profile: 'default', search: '?ui=%20Borderless%20' })).toBe('borderless');
  });

  it('giá trị ?ui= lạ thì quay về theo hồ sơ', () => {
    expect(resolveCupUiMode({ profile: 'pi', search: '?ui=abc' })).toBe('borderless');
    expect(resolveCupUiMode({ profile: 'default', search: '?ui=' })).toBe('full');
  });

  it('không truyền search thì đọc window.location.search', () => {
    window.history.replaceState({}, '', '/cup.html?ui=full');
    expect(resolveCupUiMode({ profile: 'pi' })).toBe('full');
    window.history.replaceState({}, '', '/cup.html');
    expect(resolveCupUiMode({ profile: 'pi' })).toBe('borderless');
  });
});

describe('cupBorderless — thanh trạng thái chỉ hiện khi có chuyện', () => {
  it('ở chế độ full luôn hiện như cũ', () => {
    expect(isCupStatusBarVisible({ uiMode: 'full', connectionState: 'connected', paired: true })).toBe(true);
  });

  it('ở chế độ không viền: ẩn khi đã nối và đã ghép đôi, hiện khi mất nối hoặc chưa ghép đôi', () => {
    expect(isCupStatusBarVisible({ uiMode: 'borderless', connectionState: 'connected', paired: true })).toBe(false);
    expect(isCupStatusBarVisible({ uiMode: 'borderless', connectionState: 'connected', paired: false })).toBe(true);
    expect(isCupStatusBarVisible({ uiMode: 'borderless', connectionState: 'reconnecting', paired: true })).toBe(true);
    expect(isCupStatusBarVisible({ uiMode: 'borderless', connectionState: 'connecting', paired: true })).toBe(true);
    expect(isCupStatusBarVisible({ uiMode: 'borderless', connectionState: 'unpaired', paired: false })).toBe(true);
  });
});

describe('CupApp.vue — chế độ không viền trên cốc thật', () => {
  afterEach(() => {
    window.history.replaceState({}, '', '/');
  });

  it('hồ sơ pi: gắn cờ không viền, ẩn thanh trạng thái khi đã nối và hiện lại khi mất nối', async () => {
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: { transport, renderProfile: 'pi' },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await flushUi();

    expect(wrapper.find('[data-testid="cup-stage"]').attributes('data-ui-mode')).toBe('borderless');
    expect(wrapper.find('[data-testid="cup-frame"]').classes()).toContain('cup-frame--borderless');

    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();
    const bar = wrapper.find('[data-testid="cup-status-bar"]');
    expect(bar.attributes('data-visible')).toBe('false');
    expect(bar.classes()).toContain('cup-status-bar--hidden');

    transport.emitControl({ type: 'status', connection: 'reconnecting', paired: true, attempt: 1, backoff_ms: 1000 });
    await nextTick();
    expect(wrapper.find('[data-testid="cup-status-bar"]').attributes('data-visible')).toBe('true');
    expect(wrapper.find('[data-testid="cup-status-bar"]').classes()).not.toContain('cup-status-bar--hidden');

    // Cụm nút đáy chỉ bị ẩn bằng CSS, vẫn còn trong DOM nên hành vi và test cũ không đổi.
    expect(wrapper.find('[data-testid="cup-controls"]').exists()).toBe(true);
    wrapper.unmount();
  });

  it('?ui=full trên cốc: hiện đủ giao diện như trước', async () => {
    window.history.replaceState({}, '', '/cup.html?ui=full');
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: { transport, renderProfile: 'pi' },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await flushUi();
    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();

    expect(wrapper.find('[data-testid="cup-stage"]').attributes('data-ui-mode')).toBe('full');
    expect(wrapper.find('[data-testid="cup-frame"]').classes()).not.toContain('cup-frame--borderless');
    expect(wrapper.find('[data-testid="cup-status-bar"]').attributes('data-visible')).toBe('true');
    wrapper.unmount();
  });

  it('hồ sơ desktop không đổi gì', async () => {
    const transport = new MockCupTransport();
    const wrapper = mount(CupApp, {
      props: { transport, renderProfile: 'default' },
      global: { stubs: { VRMEngine: VRMEngineStub } },
    });
    await flushUi();
    transport.emitControl({ type: 'status', connection: 'connected', paired: true });
    await nextTick();

    expect(wrapper.find('[data-testid="cup-stage"]').attributes('data-ui-mode')).toBe('full');
    expect(wrapper.find('[data-testid="cup-status-bar"]').attributes('data-visible')).toBe('true');
    wrapper.unmount();
  });

  it('CSS: khi đang nghe ở chế độ không viền không còn khung viền xanh quanh mép màn', () => {
    const block = CUP_APP_SOURCE.match(
      /\.cup-stage \.cup-frame--borderless\.cup-frame--listening\s*\{([^}]*)\}/,
    );
    expect(block).not.toBeNull();
    expect(block?.[1]).toMatch(/box-shadow:\s*none/);
    expect(block?.[1]).toMatch(/outline:\s*none/);

    // Luật không viền phải nằm SAU luật viền xanh `outline` của hồ sơ pi để thắng thứ tự CSS.
    const piOutlineAt = CUP_APP_SOURCE.indexOf('.cup-stage--pi .cup-frame--listening {');
    const borderlessAt = CUP_APP_SOURCE.indexOf('.cup-stage .cup-frame--borderless.cup-frame--listening');
    expect(piOutlineAt).toBeGreaterThan(-1);
    expect(borderlessAt).toBeGreaterThan(piOutlineAt);
  });

  it('CSS: chế độ không viền ẩn nút đáy, dòng cầu nối, biểu ngữ đang nói và bỏ hộp của đèn báo', () => {
    const hide = CUP_APP_SOURCE.match(
      /\.cup-stage \.cup-frame--borderless \.cup-controls,[^{]*\{([^}]*)\}/,
    );
    expect(hide).not.toBeNull();
    expect(hide?.[0]).toContain('.cup-status-indicator');
    expect(hide?.[0]).toContain('.cup-speaking-banner');
    expect(hide?.[0]).toContain('.cup-status-bar--hidden');
    expect(hide?.[1]).toMatch(/display:\s*none/);

    const unbox = CUP_APP_SOURCE.match(
      /\.cup-stage \.cup-frame--borderless \.cup-listening-banner,[^{]*\{([^}]*)\}/,
    );
    expect(unbox).not.toBeNull();
    expect(unbox?.[0]).toContain('.cup-mic-muted-banner');
    expect(unbox?.[1]).toMatch(/background:\s*transparent/);
    expect(unbox?.[1]).toMatch(/box-shadow:\s*none/);
  });
});
