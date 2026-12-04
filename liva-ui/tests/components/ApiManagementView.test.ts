import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { defineComponent, h, KeepAlive, nextTick, ref } from "vue";

const isConnectedRef = ref(false);
const configDataRef = ref<Record<string, unknown>>({});
const initMock = vi.fn();
const updateConfigMock = vi.fn();

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    isConnected: isConnectedRef,
    configData: configDataRef,
    init: initMock,
    updateConfig: updateConfigMock,
  }),
}));

const toastSuccessMock = vi.fn();
const toastErrorMock = vi.fn();
vi.mock("../../src/composables/useToast", () => ({
  useToast: () => ({
    success: toastSuccessMock,
    error: toastErrorMock,
    info: vi.fn(),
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

describe("ApiManagementView.vue — public integration settings & write-only Stronghold boundary", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vaultStore.clear();
    isConnectedRef.value = false;
    configDataRef.value = {
      ai: {
        provider: "local",
        localModelsDir: "E:/models",
        routerModel: "gemma-4",
        expertModel: "qwen-3",
        temperature: 0.4,
        maxTokens: 1024,
        topP: 0.95,
      },
      integrations: {},
    };
  });

  it("initializes gateway if disconnected, hydrates public config, and queries Stronghold presence for all 8 secret keys", async () => {
    vaultStore.set("ai/cloud_api_key", "already-saved");
    vaultStore.set("telegram/bot_token", "already-saved");

    const show = ref(true);
    const Host = defineComponent({
      setup() {
        return () => h(KeepAlive, null, { default: () => (show.value ? h(ApiManagementView) : null) });
      },
    });

    const wrapper = mount(Host);
    await flushPromises();

    expect(initMock).toHaveBeenCalledTimes(1);
    // KeepAlive triggers both onMounted and onActivated on initial mount
    expect(hasVaultSecretMock).toHaveBeenCalledWith("ai/cloud_api_key");
    expect(hasVaultSecretMock).toHaveBeenCalledWith("google/client_secret");
    expect(wrapper.text()).toContain("Đã cấu hình 2/8 secret.");

    // Reactivate under KeepAlive refreshes presence
    vaultStore.set("weather/api_key", "new-secret");
    show.value = false;
    await nextTick();
    show.value = true;
    await flushPromises();
    expect(wrapper.text()).toContain("Đã cấu hình 3/8 secret.");

    wrapper.unmount();
  });

  it("toggles all 8 integration cards, flips all secret visibility buttons, stores secrets ONLY in Stronghold (never in updateConfig), and clears inputs", async () => {
    isConnectedRef.value = true;
    const wrapper = mount(ApiManagementView);
    await flushPromises();
    expect(initMock).not.toHaveBeenCalled();

    // Enable all 8 integration checkboxes
    const checkboxes = wrapper.findAll('input[type="checkbox"]');
    expect(checkboxes).toHaveLength(8);
    for (const cb of checkboxes) {
      await cb.setValue(true);
    }

    // Toggle every "Hiện" / "Ẩn" secret visibility button and verify input type switches password -> text -> password
    const toggleButtons = wrapper.findAll(".input-with-toggle button");
    expect(toggleButtons).toHaveLength(7);
    for (const btn of toggleButtons) {
      const input = btn.element.parentElement?.querySelector("input") as HTMLInputElement;
      expect(input.type).toBe("password");
      expect(btn.text()).toBe("Hiện");
      await btn.trigger("click");
      expect(input.type).toBe("text");
      expect(btn.text()).toBe("Ẩn");
    }

    // Fill public + write-only secret inputs
    const setByPlaceholder = async (needle: string, val: string) => {
      const inp = wrapper.findAll("input:not([type='checkbox'])").find((el) =>
        (el.attributes("placeholder") || "").includes(needle),
      );
      expect(inp, `missing input with placeholder containing "${needle}"`).toBeDefined();
      await inp!.setValue(val);
    };

    await setByPlaceholder("generativelanguage", "https://api.example.test/v1");
    await setByPlaceholder("AI API Key", "FAKE_AI_KEY");
    await setByPlaceholder("gemini-2.5-flash", "gemini-2.5-pro");
    await setByPlaceholder("api.groq.com", "https://whisper.example.test");
    await setByPlaceholder("tvly-", "FAKE_TAVILY_KEY");
    await setByPlaceholder("Khóa API Weather", "FAKE_WEATHER_KEY");
    await setByPlaceholder("123456789:AA", "FAKE_TELEGRAM_TOKEN");
    await setByPlaceholder("Ví dụ: 123456789", "998877");
    await setByPlaceholder("bot_id:secret", "FAKE_ZALO_TOKEN");
    await setByPlaceholder("App ID...", "zalo-app-42");
    await setByPlaceholder("App Secret...", "FAKE_ZALO_SECRET");
    await setByPlaceholder("Auto-detect", "zalo-user-7");
    await setByPlaceholder("imap.gmail.com", "imap.example.test");
    await setByPlaceholder("993", "995");
    await setByPlaceholder("user@gmail.com", "lyra@example.test");
    await setByPlaceholder("abcd efgh", "FAKE_APP_PASSWORD");
    await setByPlaceholder("GOCSPX-", "FAKE_GOOGLE_SECRET");

    await wrapper.get(".actions button.btn-primary").trigger("click");
    await flushPromises();

    // All 8 secrets written exclusively to Stronghold
    expect(storeVaultSecretMock).toHaveBeenCalledTimes(8);
    expect(vaultStore.get("ai/cloud_api_key")).toBe("FAKE_AI_KEY");
    expect(vaultStore.get("search/tavily_api_key")).toBe("FAKE_TAVILY_KEY");
    expect(vaultStore.get("weather/api_key")).toBe("FAKE_WEATHER_KEY");
    expect(vaultStore.get("telegram/bot_token")).toBe("FAKE_TELEGRAM_TOKEN");
    expect(vaultStore.get("zalo/access_token")).toBe("FAKE_ZALO_TOKEN");
    expect(vaultStore.get("zalo/app_secret")).toBe("FAKE_ZALO_SECRET");
    expect(vaultStore.get("email/password")).toBe("FAKE_APP_PASSWORD");
    expect(vaultStore.get("google/client_secret")).toBe("FAKE_GOOGLE_SECRET");

    // Public config sent to gateway MUST NOT contain any secret value
    expect(updateConfigMock).toHaveBeenCalledTimes(1);
    const serializedConfig = JSON.stringify(updateConfigMock.mock.calls[0][0]);
    for (const secret of [
      "FAKE_AI_KEY",
      "FAKE_TAVILY_KEY",
      "FAKE_WEATHER_KEY",
      "FAKE_TELEGRAM_TOKEN",
      "FAKE_ZALO_TOKEN",
      "FAKE_ZALO_SECRET",
      "FAKE_APP_PASSWORD",
      "FAKE_GOOGLE_SECRET",
    ]) {
      expect(serializedConfig).not.toContain(secret);
    }
    expect(updateConfigMock).toHaveBeenCalledWith({
      ai: expect.objectContaining({
        provider: "cloud",
        cloudBaseUrl: "https://api.example.test/v1",
        cloudModel: "gemini-2.5-pro",
        routerModel: "gemma-4",
      }),
      integrations: expect.objectContaining({
        whisperCloudEnabled: true,
        whisperCloudUrl: "https://whisper.example.test",
        tavilyEnabled: true,
        weatherEnabled: true,
        telegramEnabled: true,
        telegramAllowedIds: "998877",
        zaloEnabled: true,
        zaloAppId: "zalo-app-42",
        zaloUserId: "zalo-user-7",
        emailEnabled: true,
        emailHost: "imap.example.test",
        emailPort: "995",
        emailUser: "lyra@example.test",
        googleEnabled: true,
      }),
    });

    // Write-only secret inputs cleared immediately & count updated to 8/8
    expect(wrapper.text()).toContain("Đã cấu hình 8/8 secret.");
    expect(toastSuccessMock).toHaveBeenCalledTimes(1);
    expect(wrapper.get(".hint").text()).toContain("Stronghold");

    wrapper.unmount();
  });

  it("reports error toast and keeps UI unlocked if Stronghold storage fails", async () => {
    isConnectedRef.value = true;
    storeVaultSecretMock.mockRejectedValueOnce(new Error("Stronghold vault locked"));

    const wrapper = mount(ApiManagementView);
    await flushPromises();

    await wrapper.findAll('input[type="checkbox"]')[0].setValue(true);
    const secretInput = wrapper.findAll("input").find((el) =>
      (el.attributes("placeholder") || "").includes("AI API Key"),
    );
    await secretInput!.setValue("FAKE_AI_FAIL_KEY");

    await wrapper.get(".actions button.btn-primary").trigger("click");
    await flushPromises();

    expect(toastErrorMock).toHaveBeenCalledWith(expect.stringContaining("Stronghold vault locked"));
    expect(wrapper.get(".hint").text()).toContain("Stronghold vault locked");
    expect(updateConfigMock).not.toHaveBeenCalled();
    expect((wrapper.get(".actions button.btn-primary").element as HTMLButtonElement).disabled).toBe(false);

    wrapper.unmount();
  });
});
