import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { mount, flushPromises } from '@vue/test-utils';
import { nextTick, ref } from 'vue';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const {
  toastMock,
  gatewayMock,
  configDataRef,
  userProfileRef,
  avatarModels3DRef,
  avatarModels2DRef,
  memoryDataRef,
  tasksListRef,
  isConnectedRef,
} = vi.hoisted(() => ({
  toastMock: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  },
  gatewayMock: {
    configData: null as unknown,
    userProfile: null as unknown,
    avatarModels3D: null as unknown,
    avatarModels2D: null as unknown,
    memoryData: null as unknown,
    tasksList: null as unknown,
    isConnected: null as unknown,
    observationConsent: null as unknown,
    systemStatus: null as unknown,
    sendMsg: vi.fn(),
    updateConfig: vi.fn().mockResolvedValue(undefined),
    init: vi.fn(),
    destroy: vi.fn(),
    onMemoryResetResult: vi.fn(),
    offMemoryResetResult: vi.fn(),
    onMemoryUpdated: vi.fn(),
    offMemoryUpdated: vi.fn(),
    onTaskPlanReply: vi.fn(),
    offTaskPlanReply: vi.fn(),
    saveUserProfile: vi.fn(),
    registerCallback: vi.fn(),
    unregisterCallback: vi.fn(),
  },
  configDataRef: { current: null as unknown },
  userProfileRef: { current: null as unknown },
  avatarModels3DRef: { current: null as unknown },
  avatarModels2DRef: { current: null as unknown },
  memoryDataRef: { current: null as unknown },
  tasksListRef: { current: null as unknown },
  isConnectedRef: { current: null as unknown },
}));

const _configData = ref<Record<string, unknown>>({});
const _userProfile = ref<Record<string, unknown>>({ language: 'vi-VN' });
const _avatarModels3D = ref<Record<string, unknown>[]>([]);
const _avatarModels2D = ref<Record<string, unknown>[]>([]);
const _memoryData = ref<Record<string, unknown>>({
  l0: [],
  l0_5: '',
  facts: [],
  events: [],
  vectors: [],
});
const _tasksList = ref<Record<string, unknown>[]>([]);
const _isConnected = ref(true);
const _observationConsent = ref({ granted: false, active: false, updatedAt: null });
const _systemStatus = ref({});

configDataRef.current = _configData;
userProfileRef.current = _userProfile;
avatarModels3DRef.current = _avatarModels3D;
avatarModels2DRef.current = _avatarModels2D;
memoryDataRef.current = _memoryData;
tasksListRef.current = _tasksList;
isConnectedRef.current = _isConnected;

gatewayMock.configData = _configData;
gatewayMock.userProfile = _userProfile;
gatewayMock.avatarModels3D = _avatarModels3D;
gatewayMock.avatarModels2D = _avatarModels2D;
gatewayMock.memoryData = _memoryData;
gatewayMock.tasksList = _tasksList;
gatewayMock.isConnected = _isConnected;
gatewayMock.observationConsent = _observationConsent;
gatewayMock.systemStatus = _systemStatus;

vi.mock('/liva-logo.png', () => ({ default: 'liva-logo.png' }));

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    minimize: vi.fn().mockResolvedValue(undefined),
    maximize: vi.fn().mockResolvedValue(undefined),
    unmaximize: vi.fn().mockResolvedValue(undefined),
    hide: vi.fn().mockResolvedValue(undefined),
    isMaximized: vi.fn().mockResolvedValue(false),
  }),
}));

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn().mockResolvedValue(null),
}));

vi.mock('@tauri-apps/plugin-process', () => ({
  relaunch: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('../../src/utils/HardwareDetector', () => ({
  detectOptimalEngine: vi.fn(() => '3D'),
  profileHardware: vi.fn(() => ({
    gpu: 'MockGPU',
    ram: 16,
    cores: 8,
    webglVersion: 2,
    maxTextureSize: 4096,
    recommendedEngine: '3D',
  })),
}));

vi.mock('../../src/utils/logger', () => ({
  logger: { info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

vi.mock('../../src/composables/useToast', () => ({
  useToast: () => toastMock,
}));

vi.mock('../../src/composables/useGateway', () => ({
  useGateway: () => gatewayMock,
}));

import { useI18n } from '../../src/composables/useI18n';
import {
  a11yEnUS,
  a11yViVN,
  translateA11y,
  type A11yLabelKey,
} from '../../src/composables/a11yLabels';
import {
  FONT_SIZE_OPTIONS,
  FONT_SIZE_STORAGE_KEY,
  attachFontSizeStorageSync,
  initFontSize,
  normalizeFontSize,
  readStoredFontSize,
  setFontSize,
  useFontSize,
} from '../../src/composables/useFontSize';

import TitleBar from '../../src/components/dashboard/TitleBar.vue';
import Sidebar from '../../src/components/dashboard/Sidebar.vue';
import AISettings from '../../src/components/dashboard/AISettings.vue';
import AvatarGallery from '../../src/components/dashboard/AvatarGallery.vue';
import MemoryViewer from '../../src/components/dashboard/MemoryViewer.vue';
import TaskManager from '../../src/components/dashboard/TaskManager.vue';
import SettingsView from '../../src/components/dashboard/SettingsView.vue';
import ToolPanel from '../../src/components/ToolPanel.vue';
import CupInfoOverlay from '../../src/cup/CupInfoOverlay.vue';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const SRC_ROOT = path.resolve(__dirname, '../../src');

// 5 tệp avatar thuộc vùng cấm không được phép sửa (quy tắc dự án)
const FORBIDDEN_AVATAR_FILES = new Set([
  'components/VRMEngine.vue',
  'composables/use3DModel.ts',
  'composables/useAvatarWorkerBridge.ts',
  'workers/avatarWorker.ts',
  'composables/avatarEmotionLayer.ts',
]);

function walkVueFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...walkVueFiles(full));
    } else if (entry.name.endsWith('.vue')) {
      out.push(full);
    }
  }
  return out;
}

function stripTemplateCommentsAndSvgs(inner: string): string {
  return inner
    .replace(/<!--[\s\S]*?-->/g, '')
    .replace(/<svg\b[\s\S]*?<\/svg>/gi, '')
    .replace(/<[^>]+>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

function isIconOnlyContent(visible: string): boolean {
  if (!visible) return true;
  if (visible.includes('{{')) return false;
  // Loại bỏ biểu tượng / mũi tên / dấu đóng / emoji, kiểm tra còn chữ cái hay số không
  const stripped = visible.replace(/[\p{P}\p{S}\p{Z}\uFE0F\u200D]/gu, '');
  return stripped.length === 0;
}

function findIconOnlyButtonsMissingAriaLabel(srcRoot: string): string[] {
  const violations: string[] = [];
  const btnRe = /<button\b([^>]*)>([\s\S]*?)<\/button>/gi;

  for (const filePath of walkVueFiles(srcRoot)) {
    const rel = path.relative(srcRoot, filePath).replace(/\\/g, '/');
    if (FORBIDDEN_AVATAR_FILES.has(rel)) continue;

    const raw = fs.readFileSync(filePath, 'utf-8');
    const tplMatch = raw.match(/<template>([\s\S]*)<\/template>/i);
    if (!tplMatch) continue;
    const tpl = tplMatch[1];

    for (const match of tpl.matchAll(btnRe)) {
      const attrs = match[1] ?? '';
      const inner = match[2] ?? '';
      const hasAria =
        /(?:^|\s):?aria-label\s*=/.test(attrs) ||
        /(?:^|\s):?aria-labelledby\s*=/.test(attrs);
      if (hasAria) continue;

      const visible = stripTemplateCommentsAndSvgs(inner);
      if (isIconOnlyContent(visible)) {
        const line = tpl.slice(0, match.index ?? 0).split(/\r?\n/).length;
        violations.push(`${rel}:template+L${line} (visible="${visible}")`);
      }
    }
  }
  return violations;
}

describe('K68 (A11Y-BASICS) — aria-label cho nút chỉ-icon & cỡ chữ 3 mức', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    document.documentElement.removeAttribute('data-font-size');
    document.documentElement.style.removeProperty('--liva-font-scale');
    document.documentElement.style.removeProperty('--liva-font-size-base');
    document.documentElement.style.removeProperty('--liva-root-font-size');
    _userProfile.value = { language: 'vi-VN' };
    _configData.value = {
      avatar: { engineMode: 'auto', activeType: '3d' },
      ui: { activeModel: { filename: 'custom/hero.vrm' } },
    };
    _avatarModels3D.value = [
      {
        name: 'CustomHero',
        filename: 'custom/hero.vrm',
        size: '12 MB',
        isActive: true,
        format: 'vrm',
      },
      {
        name: 'SpareBot',
        filename: 'custom/spare.vrm',
        size: '8 MB',
        isActive: false,
        format: 'vrm',
      },
    ];
    _avatarModels2D.value = [];
    _memoryData.value = {
      l0: [],
      l0_5: '',
      facts: [
        { id: 1, key: 'hobby', value: 'coding', category: 'personal', locked: false },
        { id: 2, key: 'name', value: 'Lyra', category: 'identity', locked: true },
      ],
      events: [],
      vectors: [],
    };
    _tasksList.value = [
      {
        id: 'task-1',
        title: 'Viết báo cáo K68',
        description: 'Kiểm tra trợ năng',
        status: 'pending',
        priority: 'high',
        createdAt: '2026-12-07T10:00:00Z',
      },
    ];
    useI18n().setPreviewLanguage(null);
    initFontSize();
  });

  afterEach(() => {
    useI18n().setPreviewLanguage(null);
    localStorage.clear();
    document.documentElement.removeAttribute('data-font-size');
    document.documentElement.style.removeProperty('--liva-font-scale');
    document.documentElement.style.removeProperty('--liva-font-size-base');
    document.documentElement.style.removeProperty('--liva-root-font-size');
  });

  describe('1. Hàng rào tĩnh chống lùi: 0 nút chỉ-icon thiếu aria-label trong liva-ui/src', () => {
    it('mọi <button> chỉ có icon/SVG/ký hiệu trong toàn bộ .vue (trừ 5 tệp avatar vùng cấm) đều có aria-label', () => {
      const violations = findIconOnlyButtonsMissingAriaLabel(SRC_ROOT);
      expect(violations).toEqual([]);
    });

    it('WidgetApp.vue và App.vue gắn :aria-label cho đủ các nút chỉ-icon', () => {
      const widgetSrc = fs.readFileSync(path.join(SRC_ROOT, 'WidgetApp.vue'), 'utf-8');
      for (const expectedBinding of [
        ":aria-label=\"t('a11y_dismiss_error')\"",
        ":aria-label=\"t('wg_new_chat')\"",
        ":aria-label=\"t('wg_send')\"",
        ":aria-label=\"t('wg_collapse')\"",
        ":aria-label=\"t('wg_theme')\"",
        ":aria-label=\"t('a11y_toggle_diagnostics')\"",
        ":aria-label=\"t('wg_settings')\"",
        ":aria-label=\"t('a11y_expand_widget')\"",
      ]) {
        expect(widgetSrc).toContain(expectedBinding);
      }
      expect(widgetSrc).toMatch(/data-testid="desktop-mic-btn"[\s\S]*?:aria-label=/);

      const appSrc = fs.readFileSync(path.join(SRC_ROOT, 'App.vue'), 'utf-8');
      expect(appSrc).toContain(":aria-label=\"t('wg_send')\"");
    });

    it('bảo toàn tách gói Cốc (K17): a11yLabels.ts, useFontSize.ts và CupInfoOverlay.vue không import useGateway hay @tauri-apps', () => {
      for (const rel of [
        'composables/a11yLabels.ts',
        'composables/useFontSize.ts',
        'cup/CupInfoOverlay.vue',
      ]) {
        const content = fs.readFileSync(path.join(SRC_ROOT, rel), 'utf-8');
        expect(content).not.toMatch(/from\s+['"][^'"]*useGateway/);
        expect(content).not.toMatch(/from\s+['"]@tauri-apps\//);
      }
    });
  });

  describe('2. Đủ khóa song ngữ vi-VN và en-US trong a11yLabels & useI18n', () => {
    it('mọi khóa K68 đều dịch khác rỗng và khác tên khóa gốc ở cả vi-VN lẫn en-US (gồm cả wg_send)', () => {
      const { t, setPreviewLanguage } = useI18n();
      const keys = Object.keys(a11yEnUS) as A11yLabelKey[];
      expect(keys.length).toBeGreaterThanOrEqual(20);

      for (const lang of ['vi-VN', 'en-US'] as const) {
        setPreviewLanguage(lang);
        for (const key of keys) {
          const translated = t(key);
          expect(translated, `${lang}:${key}`).toBeTruthy();
          expect(translated, `${lang}:${key} không được rơi về khóa gốc`).not.toBe(key);
          expect(translateA11y(key, lang)).toBe(lang === 'en-US' ? a11yEnUS[key] : a11yViVN[key]);
        }
      }
    });
  });

  describe('3. Kiểm tra aria-label đã dịch khi mount component thật (vi-VN & en-US)', () => {
    const languages: Array<'vi-VN' | 'en-US'> = ['vi-VN', 'en-US'];

    it.each(languages)('TitleBar.vue có aria-label cho cả 4 nút chỉ-icon (%s)', async (lang) => {
      useI18n().setPreviewLanguage(lang);
      const wrapper = mount(TitleBar);
      const buttons = wrapper.findAll('.titlebar-btn');
      expect(buttons).toHaveLength(4);
      for (const btn of buttons) {
        const label = btn.attributes('aria-label');
        expect(label).toBeTruthy();
        expect(label).not.toMatch(/^tb_/);
      }
      // Chuyển theme cập nhật aria-label tương ứng
      const before = buttons[0].attributes('aria-label');
      await buttons[0].trigger('click');
      expect(buttons[0].attributes('aria-label')).not.toBe(before);
      wrapper.unmount();
    });

    it.each(languages)('Sidebar.vue có aria-label cho nút cài đặt chỉ-icon (%s)', (lang) => {
      useI18n().setPreviewLanguage(lang);
      const wrapper = mount(Sidebar, { props: { activePage: 'avatar' } });
      const settingsBtn = wrapper.find('.sidebar-footer .sidebar-btn');
      expect(settingsBtn.exists()).toBe(true);
      const label = settingsBtn.attributes('aria-label');
      expect(label).toBe(lang === 'vi-VN' ? 'Cài đặt' : 'Settings');
      wrapper.unmount();
    });

    it.each(languages)('AISettings.vue có aria-label cho cả 3 nút chọn tệp 📂 (%s)', async (lang) => {
      useI18n().setPreviewLanguage(lang);
      const wrapper = mount(AISettings);
      await flushPromises();
      const pickers = wrapper.findAll('.input-with-btn button.btn-secondary');
      expect(pickers.length).toBeGreaterThanOrEqual(3);
      for (const btn of pickers) {
        const label = btn.attributes('aria-label');
        expect(label).toBeTruthy();
        expect(label).not.toMatch(/^a11y_/);
      }
      expect(pickers[0].attributes('aria-label')).toBe(
        translateA11y('a11y_pick_router_model', lang),
      );
      expect(pickers[1].attributes('aria-label')).toBe(
        translateA11y('a11y_pick_expert_model', lang),
      );
      expect(pickers[2].attributes('aria-label')).toBe(
        translateA11y('a11y_pick_mmproj_model', lang),
      );
      wrapper.unmount();
    });

    it.each(languages)('AvatarGallery.vue có aria-label cho nút xoá mô hình 🗑️ (%s)', async (lang) => {
      useI18n().setPreviewLanguage(lang);
      const wrapper = mount(AvatarGallery);
      _avatarModels3D.value = [..._avatarModels3D.value];
      await nextTick();
      await flushPromises();
      const deleteBtn = wrapper.find('.model-actions button.btn-danger');
      expect(deleteBtn.exists()).toBe(true);
      expect(deleteBtn.attributes('aria-label')).toBe(translateA11y('a11y_delete_avatar', lang));
      wrapper.unmount();
    });

    it.each(languages)(
      'MemoryViewer.vue có aria-label phân biệt trạng thái khóa/mở trên nút 🗑️ (%s)',
      async (lang) => {
        useI18n().setPreviewLanguage(lang);
        const wrapper = mount(MemoryViewer);
        // Chuyển sang tab L3 Facts (nút thứ 5 trong thanh tab)
        const tabs = wrapper.findAll('.tab-btn');
        await tabs[tabs.length - 1].trigger('click');
        await nextTick();
        const delBtns = wrapper.findAll('button.btn-delete');
        expect(delBtns).toHaveLength(2);
        expect(delBtns[0].attributes('aria-label')).toBe(translateA11y('a11y_delete_fact', lang));
        expect(delBtns[1].attributes('aria-label')).toBe(
          translateA11y('a11y_fact_locked_delete', lang),
        );
        wrapper.unmount();
      },
    );

    it.each(languages)(
      'TaskManager.vue có aria-label cho cả 3 nút chỉ-icon (✕ đóng, ➤ gửi, 🗑️ xoá) (%s)',
      async (lang) => {
        useI18n().setPreviewLanguage(lang);
        const wrapper = mount(TaskManager);
        await nextTick();
        // Mở khung lập kế hoạch để hiển thị cả nút ✕ và ➤
        const planBtn = wrapper.find('.tc-actions button.btn-accent');
        expect(planBtn.exists()).toBe(true);
        await planBtn.trigger('click');
        await nextTick();

        const closePlanBtn = wrapper.find('.plan-header button');
        const sendPlanBtn = wrapper.find('button.plan-send');
        const deleteTaskBtn = wrapper.find('.tc-actions button.btn-ghost');

        expect(closePlanBtn.attributes('aria-label')).toBe(
          translateA11y('a11y_close_planning', lang),
        );
        expect(sendPlanBtn.attributes('aria-label')).toBe(
          translateA11y('a11y_send_plan_msg', lang),
        );
        expect(deleteTaskBtn.attributes('aria-label')).toBe(
          translateA11y('a11y_delete_task', lang),
        );
        wrapper.unmount();
      },
    );

    it.each(languages)('ToolPanel.vue có aria-label song ngữ trên nút × (%s)', (lang) => {
      useI18n().setPreviewLanguage(lang);
      const wrapper = mount(ToolPanel, {
        props: { tool: 'get_weather', state: 'done', payload: 'Hà Nội: 26°C, quang' },
      });
      const closeBtn = wrapper.find('button.tool-panel__close');
      expect(closeBtn.attributes('aria-label')).toBe(
        translateA11y('a11y_close_tool_panel', lang),
      );
      wrapper.unmount();
    });

    it.each(languages)(
      'CupInfoOverlay.vue có aria-label song ngữ cho dialog và nút ✕ (%s)',
      (lang) => {
        useI18n().setPreviewLanguage(lang);
        const wrapper = mount(CupInfoOverlay, {
          props: {
            info: {
              serverEndpoint: '192.168.1.25:9443',
              cupAddress: 'http://127.0.0.1:4173',
              paired: true,
              pairingLabel: 'Đã ghép đôi',
              connectionLabel: 'Đã kết nối',
              serverFingerprintShort: 'ab12cd34',
              appVersion: '0.1.0',
              bodyLinkVersion: 'v1',
            },
          },
        });
        expect(wrapper.get('[data-testid="cup-info-overlay"]').attributes('aria-label')).toBe(
          translateA11y('a11y_cup_info_dialog', lang),
        );
        expect(wrapper.get('[data-testid="cup-info-close"]').attributes('aria-label')).toBe(
          translateA11y('a11y_cup_info_close', lang),
        );
        wrapper.unmount();
      },
    );
  });

  describe('4. Tùy chọn cỡ chữ 3 mức (small / medium / large), biến CSS gốc & bền vững sau reload', () => {
    it('dashboard.css và style.css khai báo và dùng biến CSS cỡ chữ gốc', () => {
      const dashCss = fs.readFileSync(path.join(SRC_ROOT, 'dashboard.css'), 'utf-8');
      const widgetCss = fs.readFileSync(path.join(SRC_ROOT, 'style.css'), 'utf-8');
      for (const css of [dashCss, widgetCss]) {
        expect(css).toContain('--liva-font-scale:');
        expect(css).toContain('--liva-font-size-base:');
        expect(css).toContain('--liva-root-font-size:');
        expect(css).toContain('var(--liva-root-font-size, 16px)');
        expect(css).toContain('var(--liva-font-size-base, 14px)');
      }
    });

    it('chọn 3 mức cỡ chữ trong SettingsView cập nhật biến CSS gốc, localStorage, aria-checked và toast', async () => {
      const wrapper = mount(SettingsView);
      await flushPromises();

      const card = wrapper.get('[data-testid="font-size-setting-card"]');
      expect(card.exists()).toBe(true);
      const group = wrapper.get('[data-testid="font-size-radiogroup"]');
      expect(group.attributes('role')).toBe('radiogroup');

      // Mặc định ban đầu là medium
      expect(wrapper.get('[data-testid="font-size-btn-medium"]').attributes('aria-checked')).toBe(
        'true',
      );
      expect(document.documentElement.getAttribute('data-font-size')).toBe('medium');
      expect(document.documentElement.style.getPropertyValue('--liva-font-scale')).toBe('1');
      expect(document.documentElement.style.getPropertyValue('--liva-font-size-base')).toBe('14px');
      expect(document.documentElement.style.getPropertyValue('--liva-root-font-size')).toBe('16px');

      // Chọn Lớn (large)
      await wrapper.get('[data-testid="font-size-btn-large"]').trigger('click');
      expect(localStorage.getItem(FONT_SIZE_STORAGE_KEY)).toBe('large');
      expect(wrapper.get('[data-testid="font-size-btn-large"]').attributes('aria-checked')).toBe(
        'true',
      );
      expect(wrapper.get('[data-testid="font-size-btn-medium"]').attributes('aria-checked')).toBe(
        'false',
      );
      expect(document.documentElement.getAttribute('data-font-size')).toBe('large');
      expect(document.documentElement.style.getPropertyValue('--liva-font-scale')).toBe('1.15');
      expect(document.documentElement.style.getPropertyValue('--liva-font-size-base')).toBe(
        '16.1px',
      );
      expect(document.documentElement.style.getPropertyValue('--liva-root-font-size')).toBe(
        '18.4px',
      );
      expect(toastMock.success).toHaveBeenCalledWith('✓ Đã đổi cỡ chữ sang Lớn');

      // Chọn Nhỏ (small)
      await wrapper.get('[data-testid="font-size-btn-small"]').trigger('click');
      expect(localStorage.getItem(FONT_SIZE_STORAGE_KEY)).toBe('small');
      expect(wrapper.get('[data-testid="font-size-btn-small"]').attributes('aria-checked')).toBe(
        'true',
      );
      expect(document.documentElement.getAttribute('data-font-size')).toBe('small');
      expect(document.documentElement.style.getPropertyValue('--liva-font-scale')).toBe('0.9');
      expect(document.documentElement.style.getPropertyValue('--liva-font-size-base')).toBe(
        '12.6px',
      );
      expect(document.documentElement.style.getPropertyValue('--liva-root-font-size')).toBe(
        '14.4px',
      );

      wrapper.unmount();
    });

    it('giữ nguyên mức cỡ chữ đã lưu sau khi reload (nạp mới module và mount lại SettingsView)', async () => {
      // Phiên 1: người dùng đổi sang large
      setFontSize('large');
      expect(localStorage.getItem(FONT_SIZE_STORAGE_KEY)).toBe('large');

      // Mô phỏng tải lại trang: xoá toàn bộ biến CSS & thuộc tính khỏi DOM nhưng giữ localStorage
      document.documentElement.removeAttribute('data-font-size');
      document.documentElement.style.removeProperty('--liva-font-scale');
      document.documentElement.style.removeProperty('--liva-font-size-base');
      document.documentElement.style.removeProperty('--liva-root-font-size');

      vi.resetModules();
      const reloadedMod = await import('../../src/composables/useFontSize');
      const restored = reloadedMod.initFontSize();
      expect(restored).toBe('large');
      expect(reloadedMod.useFontSize().fontSize.value).toBe('large');
      expect(document.documentElement.getAttribute('data-font-size')).toBe('large');
      expect(document.documentElement.style.getPropertyValue('--liva-font-scale')).toBe('1.15');
      expect(document.documentElement.style.getPropertyValue('--liva-font-size-base')).toBe(
        '16.1px',
      );
      expect(document.documentElement.style.getPropertyValue('--liva-root-font-size')).toBe(
        '18.4px',
      );

      // Mount lại SettingsView phải phản ánh ngay nút large đang chọn
      const { default: ReloadedSettingsView } = await import(
        '../../src/components/dashboard/SettingsView.vue'
      );
      const wrapper = mount(ReloadedSettingsView);
      await flushPromises();
      expect(wrapper.get('[data-testid="font-size-btn-large"]').attributes('aria-checked')).toBe(
        'true',
      );
      wrapper.unmount();
    });

    it('đồng bộ giữa các cửa sổ qua StorageEvent và fallback an toàn khi localStorage hỏng', () => {
      expect(FONT_SIZE_OPTIONS.map((o) => o.id)).toEqual(['small', 'medium', 'large']);
      expect(normalizeFontSize('unknown')).toBe('medium');
      expect(normalizeFontSize(null)).toBe('medium');

      localStorage.setItem(FONT_SIZE_STORAGE_KEY, 'corrupt-value');
      expect(readStoredFontSize()).toBe('medium');

      const detach = attachFontSizeStorageSync();
      window.dispatchEvent(
        new StorageEvent('storage', {
          key: FONT_SIZE_STORAGE_KEY,
          newValue: 'large',
        }),
      );
      expect(useFontSize().fontSize.value).toBe('large');
      expect(document.documentElement.style.getPropertyValue('--liva-font-scale')).toBe('1.15');

      // Sự kiện key khác không ảnh hưởng
      window.dispatchEvent(
        new StorageEvent('storage', {
          key: 'other_key',
          newValue: 'small',
        }),
      );
      expect(useFontSize().fontSize.value).toBe('large');

      // Sau khi tháo listener không nhận cập nhật nữa
      detach();
      window.dispatchEvent(
        new StorageEvent('storage', {
          key: FONT_SIZE_STORAGE_KEY,
          newValue: 'small',
        }),
      );
      expect(useFontSize().fontSize.value).toBe('large');
    });
  });
});
