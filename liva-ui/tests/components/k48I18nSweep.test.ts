/**
 * k48I18nSweep.test.ts — K48 (I18N-SWEEP, BL-29 phần 1, PR 1)
 * ============================================================
 * Kiểm chứng:
 * 1. Mọi khoá i18n mới dùng trong 5 component PR 1 đều có bản dịch khác rỗng
 *    ở cả `vi-VN` lẫn `en-US` (không trả lại nguyên tên khoá).
 * 2. Cả 5 component (`DashboardApp`, `CoTAccordion`, `ResourceMeter`,
 *    `SkeletonLoader`, `ToastContainer`) đổi đúng chữ, `title`, `aria-label`
 *    khi chuyển ngôn ngữ giữa `vi-VN` và `en-US`.
 */
import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount } from "@vue/test-utils";
import { defineComponent, h, nextTick, ref } from "vue";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

// Mock Node url to prevent JSDOM crash on Windows for root-relative URLs (matching DashboardApp.test.ts)
vi.mock("url", async (importOriginal) => {
  const original = await importOriginal<typeof import("url")>();
  return {
    ...original,
    fileURLToPath: (url: string | URL) => {
      try {
        return original.fileURLToPath(url);
      } catch {
        return "C:\\dummy_path";
      }
    },
  };
});

// Mock absolute asset path imported by DashboardApp.vue / TitleBar.vue
vi.mock("/liva-logo.png", () => ({ default: "liva-logo.png" }));

const userProfileRef = ref<{ name?: string; language?: string } | null>({
  name: "LyraUser",
  language: "vi-VN",
});
const isProfileLoadingRef = ref(false);
const gpuSetupStatusRef = ref<string | null>(null);
const configDataRef = ref<Record<string, unknown>>({ ai: { provider: "local" } });
const systemStatusRef = ref<Record<string, unknown> | null>({
  osStats: { cpuUsage: 65, livaCpuUsage: 2, gpuUsage: 18 },
  healthChecks: {
    gateway: { status: "online" },
    aiEngine: { status: "online" },
    vramGuard: { isYielded: true },
  },
});

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    userProfile: userProfileRef,
    isProfileLoading: isProfileLoadingRef,
    gpuSetupStatus: gpuSetupStatusRef,
    configData: configDataRef,
    systemStatus: systemStatusRef,
    init: vi.fn(),
    destroy: vi.fn(),
    sendMsg: vi.fn(),
  }),
}));

vi.mock("../../src/utils/logger", () => ({
  logger: {
    info: vi.fn(),
    warn: vi.fn(),
    error: vi.fn(),
    debug: vi.fn(),
  },
}));

import { useI18n } from "../../src/composables/useI18n";
import { useToast } from "../../src/composables/useToast";
import DashboardApp from "../../src/DashboardApp.vue";
import CoTAccordion from "../../src/components/CoTAccordion.vue";
import ResourceMeter from "../../src/components/ResourceMeter.vue";
import SkeletonLoader from "../../src/components/SkeletonLoader.vue";
import ToastContainer from "../../src/components/ToastContainer.vue";

const K48_PR1_FILES = [
  "src/DashboardApp.vue",
  "src/components/CoTAccordion.vue",
  "src/components/ResourceMeter.vue",
  "src/components/SkeletonLoader.vue",
  "src/components/ToastContainer.vue",
];

const K48_PR1_EXPECTED_KEYS = [
  "dash_provider_cloud",
  "dash_provider_local",
  "dash_error_title",
  "dash_error_dismiss",
  "dash_sync_label",
  "dash_services_ratio",
  "dash_loading_profile",
  "dash_gpu_wizard_title",
  "cot_reasoning_streaming",
  "cot_reasoning_done",
  "cot_tokens",
  "res_meter_machine",
  "res_meter_yield_title",
  "skeleton_loading_aria",
  "toast_close_aria",
] as const;

const dashboardStubs = {
  TitleBar: true,
  Sidebar: true,
  StatusBar: true,
  ToastContainer: true,
  OnboardingForm: true,
  AvatarGallery: { template: "<div />" },
  AISettings: true,
  ApiManagementView: true,
  VoiceManagementView: true,
  TaskManager: true,
  MemoryViewer: true,
  SkillsView: true,
  SystemView: true,
  VisionView: true,
  ReportsView: true,
  CupView: true,
  UserProfile: true,
  SettingsView: true,
  Transition: false,
};

describe("K48 PR 1 — I18N-SWEEP (vi-VN & en-US)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    userProfileRef.value = { name: "LyraUser", language: "vi-VN" };
    isProfileLoadingRef.value = false;
    gpuSetupStatusRef.value = null;
    configDataRef.value = { ai: { provider: "local" } };
    systemStatusRef.value = {
      osStats: { cpuUsage: 65, livaCpuUsage: 2, gpuUsage: 18 },
      healthChecks: {
        gateway: { status: "online" },
        aiEngine: { status: "online" },
        vramGuard: { isYielded: true },
      },
    };
    const { setPreviewLanguage } = useI18n();
    setPreviewLanguage(null);
    useToast().clear();
  });

  it("mọi khoá dùng trong 5 tệp .vue PR 1 đều có bản dịch đầy đủ ở cả vi-VN và en-US", () => {
    const uiRoot = resolve(__dirname, "../..");
    const extracted = new Set<string>();
    const keyRegex = /\bt\(\s*['"]([a-z0-9_]+)['"]/g;

    for (const relPath of K48_PR1_FILES) {
      const content = readFileSync(resolve(uiRoot, relPath), "utf-8");
      expect(content).toContain("useI18n");
      for (const match of content.matchAll(keyRegex)) {
        extracted.add(match[1]);
      }
    }

    expect([...extracted].sort()).toEqual([...K48_PR1_EXPECTED_KEYS].sort());

    const { t } = useI18n();
    for (const lang of ["vi-VN", "en-US"] as const) {
      userProfileRef.value = { name: "LyraUser", language: lang };
      for (const key of extracted) {
        const val = t(key);
        expect(val, `thiếu bản dịch ${lang} cho khoá ${key}`).not.toBe(key);
        expect(val.trim().length, `bản dịch rỗng ${lang} cho khoá ${key}`).toBeGreaterThan(0);
      }
    }
  });

  it.each([
    [
      "vi-VN",
      {
        cotStreaming: "Đang suy luận...",
        cotDone: "Quá trình suy luận",
        cotTokens: "5 token",
        machine: "Máy",
        yieldTitle: "Governor đang hạ ưu tiên để nhường máy",
        skeletonAria: "Đang tải...",
        toastCloseAria: "Đóng thông báo",
        loadingProfile: "Đang tải dữ liệu hồ sơ...",
        gpuWizard: "Trợ lý thiết lập GPU thông minh",
        syncLabel: "Đồng bộ",
        providerLocal: "GGUF cục bộ",
        servicesRatio: "2/7 dịch vụ",
        errorTitle: "Đã bắt lỗi giao diện Dashboard",
        errorDismiss: "Đóng",
      },
    ],
    [
      "en-US",
      {
        cotStreaming: "Reasoning Process...",
        cotDone: "Reasoning Process",
        cotTokens: "5 tokens",
        machine: "Host",
        yieldTitle: "Governor lowered priority to yield host resources",
        skeletonAria: "Loading...",
        toastCloseAria: "Close notification",
        loadingProfile: "Loading profile data...",
        gpuWizard: "Smart GPU Wizard",
        syncLabel: "Sync",
        providerLocal: "Local GGUF",
        servicesRatio: "2/7 services",
        errorTitle: "Dashboard Error Captured",
        errorDismiss: "Dismiss",
      },
    ],
  ])("hiển thị đúng chuỗi và thuộc tính aria/title theo ngôn ngữ %s trên cả 5 component", async (lang, expected) => {
    userProfileRef.value = { name: "LyraUser", language: lang };

    // 1. CoTAccordion
    const cot = mount(CoTAccordion, {
      props: { thinking: "1234567890123456", isStreaming: true },
    });
    expect(cot.get('[data-testid="cot-status-text"]').text()).toBe(expected.cotStreaming);
    expect(cot.get('[data-testid="cot-tokens"]').text()).toBe(expected.cotTokens);
    await cot.setProps({ isStreaming: false });
    expect(cot.get('[data-testid="cot-status-text"]').text()).toBe(expected.cotDone);
    cot.unmount();

    // 2. ResourceMeter
    const meter = mount(ResourceMeter);
    expect(meter.findAll(".nhan").map((el) => el.text())).toEqual([expected.machine, "Lyra", "GPU"]);
    expect(meter.get(".co-nhuong").attributes("title")).toBe(expected.yieldTitle);
    meter.unmount();

    // 3. SkeletonLoader
    const skeleton = mount(SkeletonLoader);
    expect(skeleton.get(".skeleton-root").attributes("aria-label")).toBe(expected.skeletonAria);
    skeleton.unmount();

    // 4. ToastContainer
    const toastWrap = mount(ToastContainer);
    useToast().info("Ping", { dismissible: true });
    await nextTick();
    expect(toastWrap.get(".toast-close-btn").attributes("aria-label")).toBe(expected.toastCloseAria);
    toastWrap.unmount();

    // 5. DashboardApp (loading, GPU splash, sync badge, error boundary)
    isProfileLoadingRef.value = true;
    gpuSetupStatusRef.value = "CUDA init";
    const dashLoading = mount(DashboardApp, { global: { stubs: dashboardStubs } });
    expect(dashLoading.get(".loading-overlay p").text()).toBe(expected.loadingProfile);
    expect(dashLoading.get(".gpu-setup-title").text()).toBe(expected.gpuWizard);
    dashLoading.unmount();

    isProfileLoadingRef.value = false;
    gpuSetupStatusRef.value = null;
    const CrashingAvatar = defineComponent({
      setup() {
        throw new Error("boom");
      },
      render() {
        return h("div");
      },
    });
    const dashErr = mount(DashboardApp, {
      global: { stubs: { ...dashboardStubs, AvatarGallery: CrashingAvatar } },
    });
    await nextTick();
    expect(dashErr.get(".dashboard-sync-badge").text()).toContain(expected.syncLabel);
    expect(dashErr.get(".dashboard-sync-badge").text()).toContain(expected.providerLocal);
    expect(dashErr.get(".dashboard-sync-badge").text()).toContain(expected.servicesRatio);
    expect(dashErr.get("main h3").text()).toBe(expected.errorTitle);
    expect(dashErr.get("main button").text()).toBe(expected.errorDismiss);
    dashErr.unmount();
  });
});
