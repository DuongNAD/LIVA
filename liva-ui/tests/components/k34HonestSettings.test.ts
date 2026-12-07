import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { nextTick, ref } from "vue";

const { toastMock, platformMock, gatewayMock } = vi.hoisted(() => ({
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
    userProfile: null as unknown,
    configData: null as unknown,
    observationConsent: null as unknown,
    init: vi.fn(),
    sendMsg: vi.fn(),
    updateConfig: vi.fn(),
    onMemoryResetResult: vi.fn(),
    offMemoryResetResult: vi.fn(),
  },
}));

const isConnectedRef = ref(true);
const userProfileRef = ref<{ language?: string } | null>({ language: "vi-VN" });
const configDataRef = ref<Record<string, unknown>>({});
const observationConsentRef = ref({ granted: false, active: false, updatedAt: null });

gatewayMock.isConnected = isConnectedRef;
gatewayMock.userProfile = userProfileRef;
gatewayMock.configData = configDataRef;
gatewayMock.observationConsent = observationConsentRef;

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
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

vi.mock("../../src/utils/logger", () => ({
  logger: { info: vi.fn(), warn: vi.fn(), debug: vi.fn(), error: vi.fn() },
}));

// Use the REAL useI18n dictionaries so both vi-VN and en-US strings are verified!
import ApiManagementView from "../../src/components/dashboard/ApiManagementView.vue";
import AISettings from "../../src/components/dashboard/AISettings.vue";
import SettingsView from "../../src/components/dashboard/SettingsView.vue";

describe("K34 HONEST-SETTINGS (BL-16, BL-17, BL-18) — bilingual vi/en & disabled unread controls", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    isConnectedRef.value = true;
    userProfileRef.value = { language: "vi-VN" };
    configDataRef.value = {
      ai: {
        provider: "local",
        localModelsDir: "/models",
        routerModel: "router.gguf",
        expertModel: "expert.gguf",
        temperature: 0.3,
        maxTokens: 2048,
        topP: 0.9,
      },
      system: {
        geolocationEnabled: false,
        digestFocusEnabled: true,
        digestInterestsEnabled: true,
      },
    };
    platformMock.hasVaultSecret.mockResolvedValue(false);
    platformMock.storeVaultSecret.mockResolvedValue(undefined);
    gatewayMock.updateConfig.mockResolvedValue(undefined);
  });

  it.each([
    ["vi-VN", "Chưa hoạt động"],
    ["en-US", "Not yet active"],
  ])("BL-16: ApiManagementView disables all 8 unread slots, states TELEGRAM_BOT_TOKEN, omits liva-gateway, and never claims saved (%s)", async (lang, expectedBadge) => {
    userProfileRef.value = { language: lang };
    const wrapper = mount(ApiManagementView);
    await flushPromises();

    // Every integration checkbox is disabled and badged honestly in vi & en
    const checkboxes = wrapper.findAll('input[type="checkbox"]');
    expect(checkboxes).toHaveLength(8);
    for (const cb of checkboxes) {
      expect((cb.element as HTMLInputElement).disabled).toBe(true);
    }
    const badges = wrapper.findAll(".badge-not-active");
    expect(badges).toHaveLength(8);
    for (const badge of badges) {
      expect(badge.text()).toBe(expectedBadge);
    }

    // Banner & Telegram card state TELEGRAM_BOT_TOKEN explicitly
    expect(wrapper.get('[data-testid="api-not-wired-banner"]').text()).toContain("TELEGRAM_BOT_TOKEN");
    expect(wrapper.get('[data-testid="integration-card-telegram"]').text()).toContain("TELEGRAM_BOT_TOKEN");

    // Zero liva-gateway leftovers
    expect(wrapper.html().toLowerCase()).not.toContain("liva-gateway");

    // Save button disabled — clicking does NOT store secrets, update config, or toast success
    const saveBtn = wrapper.get('[data-testid="api-save-btn"]');
    expect((saveBtn.element as HTMLButtonElement).disabled).toBe(true);
    await saveBtn.trigger("click");
    await flushPromises();
    expect(platformMock.storeVaultSecret).not.toHaveBeenCalled();
    expect(gatewayMock.updateConfig).not.toHaveBeenCalled();
    expect(toastMock.success).not.toHaveBeenCalled();

    wrapper.unmount();
  });

  it.each([
    ["vi-VN", "Chưa hoạt động", "GGUF"],
    ["en-US", "Not yet active", "GGUF"],
  ])("BL-17: AISettings disables Cloud API provider with explanation and disables unread inference sliders (%s)", async (lang, expectedBadge, expectedKeyword) => {
    userProfileRef.value = { language: lang };
    configDataRef.value = {
      ai: {
        provider: "cloud",
        localModelsDir: "/models",
        routerModel: "router.gguf",
        expertModel: "expert.gguf",
      },
    };
    const wrapper = mount(AISettings);
    await flushPromises();

    // Cloud API button is disabled & explained in 1 line
    const cloudBtn = wrapper.get('[data-testid="provider-cloud-btn"]');
    expect((cloudBtn.element as HTMLButtonElement).disabled).toBe(true);
    expect(cloudBtn.text()).toContain(expectedBadge);
    expect(wrapper.get('[data-testid="ai-cloud-unsupported-hint"]').text()).toContain(expectedKeyword);

    // Clicking disabled Cloud API never switches provider or renders cloud secret form
    await cloudBtn.trigger("click");
    await nextTick();
    expect(wrapper.find("#cloud-api-key").exists()).toBe(false);
    expect(wrapper.find("#local-models-dir").exists()).toBe(true);

    // Unread inference sliders are disabled and badged honestly
    expect(wrapper.get('[data-testid="ai-inference-not-active-badge"]').text()).toBe(expectedBadge);
    expect((wrapper.get("#temp-slider").element as HTMLInputElement).disabled).toBe(true);
    expect((wrapper.get("#max-tokens").element as HTMLInputElement).disabled).toBe(true);
    expect((wrapper.get("#top-p-slider").element as HTMLInputElement).disabled).toBe(true);

    // Saving repairs legacy provider=cloud back to provider=local and only writes read keys
    await wrapper.get(".save-bar .btn-primary").trigger("click");
    await flushPromises();
    expect(gatewayMock.updateConfig).toHaveBeenCalledWith({
      ai: {
        provider: "local",
        localModelsDir: "/models",
        routerModel: "router.gguf",
        expertModel: "expert.gguf",
        mmprojModel: "",
      },
    });
    expect(platformMock.storeVaultSecret).not.toHaveBeenCalled();

    wrapper.unmount();
  });

  it.each([
    ["vi-VN", "Chưa hoạt động"],
    ["en-US", "Not yet active"],
  ])("BL-18: SettingsView disables Focus & Interests Digest controls without saving while keeping geolocation active (%s)", async (lang, expectedBadge) => {
    userProfileRef.value = { language: lang };
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await nextTick();

    // Both digest sections carry the honest badge and disabled checkboxes/sub-controls
    expect(wrapper.get('[data-testid="digest-focus-not-active-badge"]').text()).toBe(expectedBadge);
    expect(wrapper.get('[data-testid="digest-interests-not-active-badge"]').text()).toBe(expectedBadge);
    expect((wrapper.get("#digestFocusEnabled").element as HTMLInputElement).disabled).toBe(true);
    expect((wrapper.get("#digestInterestsEnabled").element as HTMLInputElement).disabled).toBe(true);
    expect((wrapper.get("#digestFocusTopics").element as HTMLTextAreaElement).disabled).toBe(true);
    expect((wrapper.get("#digestInterestsHour").element as HTMLInputElement).disabled).toBe(true);

    // Triggering change/blur on disabled digest inputs never calls updateConfig or shows fake saved toast
    await wrapper.get("#digestFocusEnabled").trigger("change");
    await wrapper.get("#digestFocusTopics").trigger("blur");
    await wrapper.get("#digestInterestsEnabled").trigger("change");
    await flushPromises();
    expect(gatewayMock.updateConfig).not.toHaveBeenCalled();
    expect(toastMock.success).not.toHaveBeenCalled();

    // Real active setting (geolocationEnabled) still saves cleanly
    await wrapper.get("#isGeoEnabled").setValue(true);
    await flushPromises();
    expect(gatewayMock.updateConfig).toHaveBeenCalledTimes(1);
    expect(gatewayMock.updateConfig).toHaveBeenCalledWith({
      system: { geolocationEnabled: true },
    });
    expect(toastMock.success).toHaveBeenCalledTimes(1);

    wrapper.unmount();
  });
});
