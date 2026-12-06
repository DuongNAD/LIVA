import { defineComponent, h, nextTick, ref } from "vue";
import { flushPromises, mount } from "@vue/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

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

vi.mock("/liva-logo.png", () => ({ default: "liva-logo.png" }));
import type {
  MemoryEventItem,
  MemoryFactItem,
  MemoryL0Item,
  MemoryVectorItem,
} from "../../src/composables/useGateway";

const {
  toastMock,
  platformMock,
  gatewayMock,
  setPreviewLanguageMock,
} = vi.hoisted(() => ({
  toastMock: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  },
  platformMock: {
    platformName: "tauri" as const,
    hasVaultSecret: vi.fn(),
    storeVaultSecret: vi.fn(),
    deleteVaultSecret: vi.fn(),
  },
  gatewayMock: {
    isConnected: null as unknown,
    isProfileLoading: null as unknown,
    userProfile: null as unknown,
    configData: null as unknown,
    systemStatus: null as unknown,
    gpuSetupStatus: null as unknown,
    memoryData: null as unknown,
    init: vi.fn(),
    destroy: vi.fn(),
    sendMsg: vi.fn(),
    updateConfig: vi.fn(),
    saveUserProfile: vi.fn(),
    onMemoryUpdated: vi.fn(),
    offMemoryUpdated: vi.fn(),
    onMemoryResetResult: vi.fn(),
    offMemoryResetResult: vi.fn(),
  },
  setPreviewLanguageMock: vi.fn(),
}));

const isConnectedRef = ref(true);
const isProfileLoadingRef = ref(false);
const userProfileRef = ref<Record<string, unknown> | null>(null);
const configDataRef = ref<Record<string, unknown>>({});
const systemStatusRef = ref<Record<string, unknown>>({});
const gpuSetupStatusRef = ref<string | null>(null);
const memoryDataRef = ref<{
  l0: MemoryL0Item[];
  l0_5: string;
  facts: MemoryFactItem[];
  events: MemoryEventItem[];
  vectors: MemoryVectorItem[];
}>({
  l0: [],
  l0_5: "",
  facts: [],
  events: [],
  vectors: [],
});
const currentLangRef = ref("vi-VN");

gatewayMock.isConnected = isConnectedRef;
gatewayMock.isProfileLoading = isProfileLoadingRef;
gatewayMock.userProfile = userProfileRef;
gatewayMock.configData = configDataRef;
gatewayMock.systemStatus = systemStatusRef;
gatewayMock.gpuSetupStatus = gpuSetupStatusRef;
gatewayMock.memoryData = memoryDataRef;

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-process", () => ({
  relaunch: vi.fn(),
}));

vi.mock("../../src/platform", () => ({
  detectPlatform: () => platformMock,
}));

vi.mock("../../src/composables/useToast", () => ({
  useToast: () => toastMock,
}));

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => gatewayMock,
}));

vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    currentLang: currentLangRef,
    setPreviewLanguage: setPreviewLanguageMock,
    t: (key: string, params?: Record<string, string | number>) => {
      const viLabels: Record<string, string> = {
        pr_saved: "✓ Đã cập nhật hồ sơ cá nhân và đồng bộ AI Context!",
        pr_save_err: "Không thể lưu hồ sơ: {error}",
        set_saved: "✓ Đã lưu cài đặt hệ thống!",
        set_save_err: "Không thể lưu cài đặt: {error}",
        ai_saved: "✓ Đã lưu thành công xuống liva-config.json!",
        ai_save_err: "Không thể lưu cấu hình AI: {error}",
        ob_skip: "Bỏ qua bước này",
        ob_save_err: "Không thể lưu hồ sơ: {error}",
      };
      let text = viLabels[key] ?? key;
      if (params) {
        for (const [k, v] of Object.entries(params)) {
          text = text.replace(`{${k}}`, String(v));
        }
      }
      return text;
    },
  }),
}));

vi.mock("../../src/utils/logger", () => ({
  logger: {
    info: vi.fn(),
    warn: vi.fn(),
    debug: vi.fn(),
    error: vi.fn(),
  },
}));

import MemoryViewer from "../../src/components/dashboard/MemoryViewer.vue";
import OnboardingForm from "../../src/components/dashboard/OnboardingForm.vue";
import DashboardApp from "../../src/DashboardApp.vue";
import UserProfile from "../../src/components/dashboard/UserProfile.vue";
import SettingsView from "../../src/components/dashboard/SettingsView.vue";
import AISettings from "../../src/components/dashboard/AISettings.vue";

describe("K32 UI-BUGS regression tests (BL-13, BL-14, BL-15)", () => {
  const originalNavigatorLanguage = navigator.language;

  beforeEach(() => {
    vi.clearAllMocks();
    isConnectedRef.value = true;
    isProfileLoadingRef.value = false;
    userProfileRef.value = null;
    configDataRef.value = {};
    systemStatusRef.value = {};
    gpuSetupStatusRef.value = null;
    currentLangRef.value = "vi-VN";
    memoryDataRef.value = { l0: [], l0_5: "", facts: [], events: [], vectors: [] };
    platformMock.hasVaultSecret.mockResolvedValue(false);
    platformMock.storeVaultSecret.mockResolvedValue(undefined);
    gatewayMock.updateConfig.mockResolvedValue(undefined);
    gatewayMock.saveUserProfile.mockResolvedValue(undefined);
  });

  afterEach(() => {
    Object.defineProperty(window.navigator, "language", {
      configurable: true,
      value: originalNavigatorLanguage,
    });
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  // ── BL-13: Tab L0 reads userMsg and aiReply ────────────────────────────────
  it("BL-13: MemoryViewer L0 tab renders userMsg and aiReply turns instead of blank SYSTEM cards", async () => {
    memoryDataRef.value = {
      l0: [
        {
          id: "turn-1",
          userMsg: "Hôm nay trời thế nào?",
          aiReply: "Hôm nay nắng nhẹ 28°C.",
          timestamp: 1_764_660_000_000,
        },
      ],
      l0_5: "",
      facts: [],
      events: [],
      vectors: [],
    };

    const wrapper = mount(MemoryViewer);
    await nextTick();

    const tabBtns = wrapper.findAll(".tab-btn");
    await tabBtns[0].trigger("click");
    await nextTick();

    const cards = wrapper.findAll(".l0-message-card");
    expect(cards).toHaveLength(2);
    expect(cards[0].find(".msg-role-badge").text()).toBe("USER");
    expect(cards[0].find(".msg-content").text()).toContain("Hôm nay trời thế nào?");
    expect(cards[1].find(".msg-role-badge").text()).toBe("ASSISTANT");
    expect(cards[1].find(".msg-content").text()).toContain("Hôm nay nắng nhẹ 28°C.");

    // Search filters normalized L0 entries by userMsg / aiReply text
    await wrapper.get(".search-input").setValue("nắng nhẹ");
    expect(wrapper.findAll(".l0-message-card")).toHaveLength(1);
    expect(wrapper.get(".msg-content").text()).toContain("Hôm nay nắng nhẹ 28°C.");

    wrapper.unmount();
  });

  // ── BL-14: Onboarding language switch & dismiss rules ──────────────────────
  it("BL-14: OnboardingForm does not call saveUserProfile when auto-detecting en-US or switching language with empty name", async () => {
    Object.defineProperty(window.navigator, "language", {
      configurable: true,
      value: "en-US",
    });

    const wrapper = mount(OnboardingForm);
    await nextTick();
    await flushPromises();

    // Auto-detect on English Windows must NOT persist an empty-name profile
    expect(gatewayMock.saveUserProfile).not.toHaveBeenCalled();

    // Manually toggling language while name is still empty must preview only, NOT save profile
    await wrapper.get("#language").setValue("vi-VN");
    await nextTick();
    await wrapper.get("#language").setValue("en-US");
    await nextTick();

    expect(gatewayMock.saveUserProfile).not.toHaveBeenCalled();
    expect(setPreviewLanguageMock).toHaveBeenCalledWith("en-US");

    // Clicking skip button emits 'skip' without saving empty profile
    const skipBtn = wrapper.get('[data-testid="onboarding-skip-btn"]');
    await skipBtn.trigger("click");
    expect(wrapper.emitted("skip")).toBeTruthy();
    expect(gatewayMock.saveUserProfile).not.toHaveBeenCalled();

    wrapper.unmount();
  });

  it("BL-14: DashboardApp keeps onboarding visible when profile has empty name and only hides on complete or skip", async () => {
    vi.useFakeTimers();
    userProfileRef.value = { name: "", language: "en-US" };

    const OnboardingStub = defineComponent({
      emits: ["complete", "skip"],
      setup(_props, { emit }) {
        return () =>
          h("div", { "data-testid": "onboarding-stub" }, [
            h("button", { "data-testid": "stub-skip", onClick: () => emit("skip") }, "Skip"),
            h("button", { "data-testid": "stub-complete", onClick: () => emit("complete") }, "Done"),
          ]);
      },
    });

    const wrapper = mount(DashboardApp, {
      global: {
        stubs: {
          TitleBar: true,
          Sidebar: true,
          StatusBar: true,
          ToastContainer: true,
          OnboardingForm: OnboardingStub,
          AvatarGallery: true,
          Transition: false,
        },
      },
    });

    vi.advanceTimersByTime(3500);
    await nextTick();

    // Empty-name profile MUST still show onboarding overlay
    expect(wrapper.find(".onboarding-overlay").exists()).toBe(true);

    // Dismissing via skip hides overlay
    await wrapper.get('[data-testid="stub-skip"]').trigger("click");
    await nextTick();
    expect(wrapper.find(".onboarding-overlay").exists()).toBe(false);

    wrapper.unmount();
  });

  // ── BL-15: Real core-await save + Vietnamese error + no fake 600ms delay ──
  it("BL-15: UserProfile awaits core saveUserProfile without 600ms fake delay and surfaces Vietnamese error on failure", async () => {
    vi.useFakeTimers();
    userProfileRef.value = {
      name: "Minh",
      birthYear: "1999",
      nationality: "Việt Nam",
      language: "vi-VN",
      hobbies: "",
      preferences: "Friendly",
    };

    let resolveSave!: () => void;
    gatewayMock.saveUserProfile.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          resolveSave = resolve;
        }),
    );

    const wrapper = mount(UserProfile);
    await nextTick();

    const saveBtn = wrapper.get(".save-bar .btn-primary");
    await saveBtn.trigger("click");
    await nextTick();

    // Core has NOT responded yet — advancing 600ms MUST NOT report fake success
    await vi.advanceTimersByTimeAsync(600);
    expect(toastMock.success).not.toHaveBeenCalled();
    expect(wrapper.find(".save-message").exists()).toBe(false);

    // Core responds -> succeeds immediately without any extra fake delay
    resolveSave();
    await flushPromises();
    expect(toastMock.success).toHaveBeenCalledWith(expect.stringContaining("Đã cập nhật hồ sơ"));

    // Core rejects -> reports Vietnamese error and does NOT report success
    toastMock.success.mockClear();
    gatewayMock.saveUserProfile.mockRejectedValueOnce(new Error("ổ đĩa chỉ đọc"));
    await saveBtn.trigger("click");
    await flushPromises();

    expect(toastMock.success).not.toHaveBeenCalled();
    expect(toastMock.error).toHaveBeenCalledWith(expect.stringContaining("Không thể lưu hồ sơ"));
    expect(toastMock.error).toHaveBeenCalledWith(expect.stringContaining("ổ đĩa chỉ đọc"));

    wrapper.unmount();
  });

  it("BL-15: SettingsView awaits updateConfig without 600ms fake delay and reports Vietnamese error on reject", async () => {
    vi.useFakeTimers();
    configDataRef.value = { system: { geolocationEnabled: false } };

    let resolveSave!: () => void;
    gatewayMock.updateConfig.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          resolveSave = resolve;
        }),
    );

    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await nextTick();

    await wrapper.get("#isGeoEnabled").setValue(true);
    await nextTick();

    // While pending, advancing 600ms must NOT report success
    await vi.advanceTimersByTimeAsync(600);
    expect(toastMock.success).not.toHaveBeenCalled();

    // Once resolved, immediately confirms save
    resolveSave();
    await flushPromises();
    expect(toastMock.success).toHaveBeenCalledWith(expect.stringContaining("Đã lưu cài đặt"));

    // Reject branch: reports Vietnamese error toast and rolls back geolocation
    toastMock.success.mockClear();
    gatewayMock.updateConfig.mockRejectedValueOnce(new Error("IPC từ chối ghi"));
    await wrapper.get("#isGeoEnabled").setValue(false);
    await flushPromises();

    expect(toastMock.success).not.toHaveBeenCalled();
    expect(toastMock.error).toHaveBeenCalledWith(expect.stringContaining("Không thể lưu cài đặt"));
    expect(toastMock.error).toHaveBeenCalledWith(expect.stringContaining("IPC từ chối ghi"));

    wrapper.unmount();
  });

  it("BL-15: AISettings awaits updateConfig before showing ai_saved and shows Vietnamese error on IPC reject", async () => {
    let resolveSave!: () => void;
    gatewayMock.updateConfig.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          resolveSave = resolve;
        }),
    );

    const wrapper = mount(AISettings);
    await flushPromises();

    const saveBtn = wrapper.findAll("button").find((b) => b.classes("btn-primary"));
    expect(saveBtn).toBeDefined();

    await saveBtn!.trigger("click");
    await nextTick();

    // Must wait for updateConfig to resolve before claiming saved
    expect(toastMock.success).not.toHaveBeenCalled();
    expect(wrapper.find(".save-message").exists()).toBe(false);

    resolveSave();
    await flushPromises();
    expect(toastMock.success).toHaveBeenCalledWith(expect.stringContaining("liva-config.json"));

    // Reject from updateConfig must show Vietnamese config error (not fake success, not secret error)
    toastMock.success.mockClear();
    gatewayMock.updateConfig.mockRejectedValueOnce(new Error("lỗi ghi tệp cấu hình"));
    await saveBtn!.trigger("click");
    await flushPromises();

    expect(toastMock.success).not.toHaveBeenCalled();
    expect(toastMock.error).toHaveBeenCalledWith(expect.stringContaining("Không thể lưu cấu hình AI"));
    expect(toastMock.error).toHaveBeenCalledWith(expect.stringContaining("lỗi ghi tệp cấu hình"));

    wrapper.unmount();
  });
});
