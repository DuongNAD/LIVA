import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount } from "@vue/test-utils";
import { defineComponent, h, nextTick, ref } from "vue";

// Mock Node url to prevent JSDOM crash on Windows for root-relative URLs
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

// Mock absolute asset path
vi.mock("/liva-logo.png", () => ({ default: "liva-logo.png" }));

// Mock logger so error-boundary test asserts logging without spamming stderr
const loggerErrorMock = vi.fn();
vi.mock("../../src/utils/logger", () => ({
  logger: {
    info: vi.fn(),
    warn: vi.fn(),
    error: (...args: unknown[]) => loggerErrorMock(...args),
    debug: vi.fn(),
  },
}));

// Reactive gateway state controlled per test
const userProfileRef = ref<Record<string, unknown> | null>({ name: "John" });
const isProfileLoadingRef = ref(false);
const gpuSetupStatusRef = ref<string | null>(null);
const systemStatusRef = ref<Record<string, unknown>>({
  healthChecks: {
    gateway: { status: "online" },
    aiEngine: { status: "online" },
    orchestrator: { status: "online" },
    voiceEngine: { status: "online" },
    memory: { status: "online" },
    vramGuard: { status: "online" },
    whisper: { status: "online" },
  },
});
const configDataRef = ref<Record<string, unknown>>({
  ai: {
    provider: "local",
  },
});

const initMock = vi.fn();
const destroyMock = vi.fn();

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    userProfile: userProfileRef,
    isProfileLoading: isProfileLoadingRef,
    gpuSetupStatus: gpuSetupStatusRef,
    systemStatus: systemStatusRef,
    configData: configDataRef,
    init: initMock,
    destroy: destroyMock,
  }),
}));

// Mock useI18n
vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    t: (key: string, params?: Record<string, string | number>) => {
      if (!params) return key;
      const suffix = Object.entries(params)
        .map(([k, v]) => `${k}=${v}`)
        .join(",");
      return `${key}(${suffix})`;
    },
    currentLang: ref("en-US"),
  }),
}));

import DashboardApp from "../../src/DashboardApp.vue";

const SidebarStub = defineComponent({
  name: "Sidebar",
  props: { activePage: { type: String, required: true } },
  emits: ["navigate"],
  render() {
    return h("nav", { "data-testid": "sidebar-stub", "data-active": this.activePage }, [
      h("button", { "data-testid": "nav-bi", onClick: () => this.$emit("navigate", "bi") }, "BI"),
      h("button", { "data-testid": "nav-obsidian", onClick: () => this.$emit("navigate", "obsidian") }, "Obsidian"),
      h("button", { "data-testid": "nav-unknown", onClick: () => this.$emit("navigate", "nonexistent") }, "Unknown"),
      h("button", { "data-testid": "nav-skills", onClick: () => this.$emit("navigate", "skills") }, "Skills"),
    ]);
  },
});

const baseStubs = {
  TitleBar: true,
  Sidebar: SidebarStub,
  StatusBar: true,
  ToastContainer: true,
  OnboardingForm: { template: '<div data-testid="onboarding-stub">Onboarding</div>' },
  AvatarGallery: { template: '<div data-testid="avatar-page">Avatar</div>' },
  AISettings: true,
  ApiManagementView: true,
  VoiceManagementView: true,
  TaskManager: true,
  MemoryViewer: true,
  SkillsView: { template: '<div data-testid="skills-page">Skills</div>' },
  SystemView: true,
  VisionView: true,
  ReportsView: true,
  UserProfile: true,
  SettingsView: true,
  Transition: false,
};

describe("DashboardApp.vue", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    userProfileRef.value = { name: "John" };
    isProfileLoadingRef.value = false;
    gpuSetupStatusRef.value = null;
    configDataRef.value = { ai: { provider: "local" } };
    systemStatusRef.value = {
      healthChecks: {
        gateway: { status: "online" },
        aiEngine: { status: "online" },
        orchestrator: { status: "online" },
        voiceEngine: { status: "online" },
        memory: { status: "online" },
        vramGuard: { status: "online" },
        whisper: { status: "online" },
      },
    };
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("mounts dashboard shell, counts online/busy services, switches AI provider label, and cleans up on unmount", async () => {
    systemStatusRef.value = {
      healthChecks: {
        gateway: { status: "online" },
        aiEngine: { status: "busy" },
        orchestrator: { status: "offline" },
        voiceEngine: { status: "online" },
        memory: { status: "busy" },
        vramGuard: { status: "error" },
        whisper: undefined,
      },
    };
    const wrapper = mount(DashboardApp, { global: { stubs: baseStubs } });

    expect(initMock).toHaveBeenCalledTimes(1);
    const syncBadge = wrapper.get(".dashboard-sync-badge");
    expect(syncBadge.text()).toContain("dash_provider_local");
    expect(syncBadge.text()).toContain("dash_services_ratio(online=4,total=7)");

    configDataRef.value = { ai: { provider: "cloud" } };
    systemStatusRef.value = {};
    await nextTick();
    expect(syncBadge.text()).toContain("dash_provider_cloud");
    expect(syncBadge.text()).toContain("dash_services_ratio(online=0,total=7)");

    wrapper.unmount();
    expect(destroyMock).toHaveBeenCalledTimes(1);
  });

  it("navigates across pages including N9 BI/Obsidian UnderDevelopment placeholders and falls back to avatar for unknown routes", async () => {
    const wrapper = mount(DashboardApp, { global: { stubs: baseStubs } });

    expect(wrapper.find("[data-testid='avatar-page']").exists()).toBe(true);

    await wrapper.get("[data-testid='nav-bi']").trigger("click");
    await nextTick();
    expect(wrapper.text()).toContain("nav_bi");

    await wrapper.get("[data-testid='nav-obsidian']").trigger("click");
    await nextTick();
    expect(wrapper.text()).toContain("nav_vault");

    await wrapper.get("[data-testid='nav-unknown']").trigger("click");
    await nextTick();
    expect(wrapper.find("[data-testid='avatar-page']").exists()).toBe(true);

    wrapper.unmount();
  });

  it("releases stuck profile loading after 3500ms timeout and reveals onboarding overlay when profile is empty", async () => {
    isProfileLoadingRef.value = true;
    userProfileRef.value = {};

    const wrapper = mount(DashboardApp, { global: { stubs: baseStubs } });
    expect(wrapper.find(".loading-overlay").exists()).toBe(true);
    expect(wrapper.find(".onboarding-overlay").exists()).toBe(false);

    vi.advanceTimersByTime(3500);
    await nextTick();

    expect(isProfileLoadingRef.value).toBe(false);
    expect(wrapper.find(".loading-overlay").exists()).toBe(false);
    expect(wrapper.find(".onboarding-overlay").exists()).toBe(true);
    expect(wrapper.find("[data-testid='onboarding-stub']").exists()).toBe(true);

    userProfileRef.value = { name: "An" };
    await nextTick();
    expect(wrapper.find(".onboarding-overlay").exists()).toBe(false);

    wrapper.unmount();
  });

  it("shows Smart GPU Wizard overlay when gpuSetupStatus is non-empty", async () => {
    gpuSetupStatusRef.value = "Detecting CUDA...";
    const wrapper = mount(DashboardApp, { global: { stubs: baseStubs } });

    expect(wrapper.find(".gpu-setup-overlay").exists()).toBe(true);
    expect(wrapper.find(".gpu-setup-text").text()).toBe("Detecting CUDA...");

    gpuSetupStatusRef.value = null;
    await nextTick();
    expect(wrapper.find(".gpu-setup-overlay").exists()).toBe(false);

    wrapper.unmount();
  });

  it("captures child component render crashes via onErrorCaptured and allows dismissing the error banner", async () => {
    let shouldCrash = true;
    const CrashingSkills = defineComponent({
      name: "SkillsView",
      setup() {
        if (shouldCrash) {
          throw new Error("Simulated SkillsView boom");
        }
        return () => h("div", { "data-testid": "skills-recovered" }, "Recovered");
      },
    });

    const wrapper = mount(DashboardApp, {
      global: {
        stubs: {
          ...baseStubs,
          SkillsView: CrashingSkills,
        },
      },
    });

    await wrapper.get("[data-testid='nav-skills']").trigger("click");
    await nextTick();

    expect(loggerErrorMock).toHaveBeenCalledWith("DASHBOARD CRASH:", expect.any(Error), expect.any(String));
    expect(wrapper.text()).toContain("dash_error_title");
    expect(wrapper.text()).toContain("Simulated SkillsView boom");

    shouldCrash = false;
    await wrapper.get("main button").trigger("click");
    await nextTick();
    expect(wrapper.text()).not.toContain("dash_error_title");
    expect(wrapper.find("[data-testid='skills-recovered']").exists()).toBe(true);

    wrapper.unmount();
  });
});
