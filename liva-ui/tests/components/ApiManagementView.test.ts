import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { defineComponent, h, KeepAlive, nextTick, ref } from "vue";

const isConnectedRef = ref(false);
const configDataRef = ref<Record<string, unknown>>({});
const userProfileRef = ref<{ language?: string } | null>({ language: "vi-VN" });
const initMock = vi.fn();
const updateConfigMock = vi.fn();

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    isConnected: isConnectedRef,
    configData: configDataRef,
    userProfile: userProfileRef,
    init: initMock,
    updateConfig: updateConfigMock,
  }),
}));

const vaultStore = new Map<string, string>();
const hasVaultSecretMock = vi.fn(async (key: string) => vaultStore.has(key));
const storeVaultSecretMock = vi.fn(async (key: string, value: string) => {
  vaultStore.set(key, value);
});

vi.mock("../../src/platform", () => ({
  detectPlatform: () => ({
    platformName: "tauri",
    hasVaultSecret: hasVaultSecretMock,
    storeVaultSecret: storeVaultSecretMock,
  }),
}));

import ApiManagementView from "../../src/components/dashboard/ApiManagementView.vue";

describe("ApiManagementView.vue — honest not-yet-active integration status (K34)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vaultStore.clear();
    isConnectedRef.value = false;
    userProfileRef.value = { language: "vi-VN" };
    configDataRef.value = {};
  });

  it("initializes gateway if disconnected and queries Stronghold presence for all 8 secret keys under KeepAlive", async () => {
    vaultStore.set("ai/cloud_api_key", "already-saved");
    vaultStore.set("telegram/bot_token", "already-saved");

    const show = ref(true);
    const Host = defineComponent({
      setup() {
        return () =>
          h(KeepAlive, null, {
            default: () => (show.value ? h(ApiManagementView) : null),
          });
      },
    });

    const wrapper = mount(Host);
    await flushPromises();

    expect(initMock).toHaveBeenCalledTimes(1);
    expect(hasVaultSecretMock).toHaveBeenCalledWith("ai/cloud_api_key");
    expect(hasVaultSecretMock).toHaveBeenCalledWith("google/client_secret");
    expect(wrapper.text()).toContain("2/8");
    expect(wrapper.text()).toContain("lõi chưa đọc");

    // Reactivate under KeepAlive refreshes presence count
    vaultStore.set("weather/api_key", "new-secret");
    show.value = false;
    await nextTick();
    show.value = true;
    await flushPromises();
    expect(wrapper.text()).toContain("3/8");

    wrapper.unmount();
  });

  it("disables all 8 unread integration cards and save button, explains TELEGRAM_BOT_TOKEN, and omits liva-gateway", async () => {
    isConnectedRef.value = true;
    const wrapper = mount(ApiManagementView);
    await flushPromises();
    expect(initMock).not.toHaveBeenCalled();

    // All 8 integration checkboxes are disabled and labeled "Chưa hoạt động"
    const checkboxes = wrapper.findAll('input[type="checkbox"]');
    expect(checkboxes).toHaveLength(8);
    for (const cb of checkboxes) {
      expect((cb.element as HTMLInputElement).disabled).toBe(true);
    }

    const badges = wrapper.findAll(".badge-not-active");
    expect(badges).toHaveLength(8);
    for (const badge of badges) {
      expect(badge.text()).toBe("Chưa hoạt động");
    }

    // Telegram explicitly documents TELEGRAM_BOT_TOKEN env var
    const telegramCard = wrapper.get('[data-testid="integration-card-telegram"]');
    expect(telegramCard.text()).toContain("TELEGRAM_BOT_TOKEN");

    // No obsolete liva-gateway reference anywhere on the page
    expect(wrapper.text().toLowerCase()).not.toContain("liva-gateway");

    // Save button is disabled and never claims saved or writes secrets/config
    const saveBtn = wrapper.get('[data-testid="api-save-btn"]');
    expect((saveBtn.element as HTMLButtonElement).disabled).toBe(true);
    await saveBtn.trigger("click");
    await flushPromises();
    expect(storeVaultSecretMock).not.toHaveBeenCalled();
    expect(updateConfigMock).not.toHaveBeenCalled();

    wrapper.unmount();
  });
});
