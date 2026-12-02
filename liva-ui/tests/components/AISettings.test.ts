import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { ref, nextTick } from "vue";

const { dialogOpenMock, platformMock, toastMock, gatewayMock } = vi.hoisted(() => ({
  dialogOpenMock: vi.fn(),
  platformMock: {
    platformName: "tauri" as const,
    hasVaultSecret: vi.fn(),
    storeVaultSecret: vi.fn(),
    deleteVaultSecret: vi.fn(),
  },
  toastMock: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  },
  gatewayMock: {
    configData: null as unknown,
    sendMsg: vi.fn(),
    updateConfig: vi.fn(),
  },
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: dialogOpenMock,
}));

vi.mock("../../src/platform", () => ({
  detectPlatform: () => platformMock,
}));

vi.mock("../../src/composables/useToast", () => ({
  useToast: () => toastMock,
}));

vi.mock("../../src/utils/logger", () => ({
  logger: {
    info: vi.fn(),
    warn: vi.fn(),
    debug: vi.fn(),
    error: vi.fn(),
  },
}));

const configDataRef = ref<Record<string, unknown>>({});
gatewayMock.configData = configDataRef;

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => gatewayMock,
}));

vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    t: (key: string) => key,
  }),
}));

import AISettings from "../../src/components/dashboard/AISettings.vue";

describe("AISettings.vue", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    configDataRef.value = {};
    platformMock.hasVaultSecret.mockResolvedValue(false);
    platformMock.storeVaultSecret.mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("mounts with empty config (requests get_config), toggles providers & password visibility, and switches to FBX", async () => {
    platformMock.hasVaultSecret.mockResolvedValueOnce(true);
    const wrapper = mount(AISettings, {
      props: { currentModelFormat: "fbx" },
    });
    await flushPromises();

    expect(platformMock.hasVaultSecret).toHaveBeenCalledWith("ai/cloud_api_key");
    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("get_config");

    // Toggle to cloud provider
    const providerBtns = wrapper.findAll(".provider-btn");
    await providerBtns[1].trigger("click");
    const apiInput = wrapper.find("#cloud-api-key");
    expect(apiInput.exists()).toBe(true);
    expect(apiInput.attributes("type")).toBe("password");

    // Toggle API key visibility
    await wrapper.find(".toggle-visibility").trigger("click");
    expect(wrapper.find("#cloud-api-key").attributes("type")).toBe("text");

    // Toggle back to local provider
    await providerBtns[0].trigger("click");
    expect(wrapper.find("#local-models-dir").exists()).toBe(true);
    wrapper.unmount();
  });

  it("hydrates config from gateway without re-requesting get_config when already populated", async () => {
    configDataRef.value = {
      ai: {
        provider: "cloud",
        cloudBaseUrl: "https://example.invalid/v1",
        cloudModel: "gpt-custom",
        localModelsDir: "/models",
        routerModel: "r.gguf",
        expertModel: "e.gguf",
        temperature: 0.5,
        maxTokens: 2048,
        topP: 0.8,
      },
    };
    const wrapper = mount(AISettings);
    await flushPromises();

    expect(gatewayMock.sendMsg).not.toHaveBeenCalled();
    expect((wrapper.find("#cloud-base-url").element as HTMLInputElement).value).toBe("https://example.invalid/v1");
    expect((wrapper.find("#cloud-model").element as HTMLInputElement).value).toBe("gpt-custom");
    wrapper.unmount();
  });

  it("picks GGUF files via Tauri dialog (win/unix/plain paths & cancel) and falls back to file input", async () => {
    const wrapper = mount(AISettings);
    await flushPromises();

    const pickButtons = wrapper.findAll(".input-with-btn button");
    expect(pickButtons).toHaveLength(2);

    // 1. Cancel dialog
    dialogOpenMock.mockResolvedValueOnce(null);
    await pickButtons[0].trigger("click");
    await flushPromises();

    // 2. Router backslash path
    dialogOpenMock.mockResolvedValueOnce("D:\\Models\\router-q4.gguf");
    await pickButtons[0].trigger("click");
    await flushPromises();
    expect((wrapper.find("#local-models-dir").element as HTMLInputElement).value).toBe("D:\\Models");
    expect((wrapper.find("#router-model").element as HTMLInputElement).value).toBe("router-q4.gguf");

    // 3. Expert forward-slash path via array return
    dialogOpenMock.mockResolvedValueOnce(["/opt/ai/expert-12b.gguf"]);
    await pickButtons[1].trigger("click");
    await flushPromises();
    expect((wrapper.find("#local-models-dir").element as HTMLInputElement).value).toBe("/opt/ai");
    expect((wrapper.find("#expert-model").element as HTMLInputElement).value).toBe("expert-12b.gguf");

    // 4. Plain filename (no slash)
    dialogOpenMock.mockResolvedValueOnce("bare-router.gguf");
    await pickButtons[0].trigger("click");
    await flushPromises();
    expect((wrapper.find("#router-model").element as HTMLInputElement).value).toBe("bare-router.gguf");

    dialogOpenMock.mockResolvedValueOnce("bare-expert.gguf");
    await pickButtons[1].trigger("click");
    await flushPromises();
    expect((wrapper.find("#expert-model").element as HTMLInputElement).value).toBe("bare-expert.gguf");

    // 5. Native dialog rejects -> clicks hidden input
    const hiddenInput = wrapper.find('input[type="file"]');
    const clickSpy = vi.spyOn(hiddenInput.element as HTMLInputElement, "click").mockImplementation(() => {});
    dialogOpenMock.mockRejectedValueOnce(new Error("no tauri"));
    await pickButtons[0].trigger("click");
    await flushPromises();
    expect(clickSpy).toHaveBeenCalledTimes(1);

    // Electron file with .path for router & expert, then web File without .path
    const inputEl = hiddenInput.element as HTMLInputElement;
    Object.defineProperty(inputEl, "files", {
      configurable: true,
      value: [{ name: "r.gguf", path: "/electron/r.gguf" }],
    });
    await hiddenInput.trigger("change");
    expect((wrapper.find("#local-models-dir").element as HTMLInputElement).value).toBe("/electron");
    expect((wrapper.find("#router-model").element as HTMLInputElement).value).toBe("r.gguf");

    // Switch target to expert via fallback dialog error
    dialogOpenMock.mockRejectedValueOnce(new Error("no tauri"));
    await pickButtons[1].trigger("click");
    await flushPromises();
    Object.defineProperty(inputEl, "files", {
      configurable: true,
      value: [{ name: "e.gguf", path: "C:\\electron\\e.gguf" }],
    });
    await hiddenInput.trigger("change");
    expect((wrapper.find("#expert-model").element as HTMLInputElement).value).toBe("e.gguf");

    // Web File without .path for expert then router
    Object.defineProperty(inputEl, "files", {
      configurable: true,
      value: [{ name: "web-expert.gguf" }],
    });
    await hiddenInput.trigger("change");
    expect((wrapper.find("#expert-model").element as HTMLInputElement).value).toBe("web-expert.gguf");

    dialogOpenMock.mockRejectedValueOnce(new Error("no tauri"));
    await pickButtons[0].trigger("click");
    await flushPromises();
    Object.defineProperty(inputEl, "files", {
      configurable: true,
      value: [{ name: "web-router.gguf" }],
    });
    await hiddenInput.trigger("change");
    expect((wrapper.find("#router-model").element as HTMLInputElement).value).toBe("web-router.gguf");

    wrapper.unmount();
  });

  it("saves config with and without cloud API key, and surfaces vault store error", async () => {
    const wrapper = mount(AISettings);
    await flushPromises();

    // Switch to cloud & enter API key
    await wrapper.findAll(".provider-btn")[1].trigger("click");
    await wrapper.find("#cloud-api-key").setValue("sk-secret-value");

    const saveBtn = wrapper.findAll("button").find((b) => b.text().includes("ai_save") || b.classes("btn-primary"));
    expect(saveBtn).toBeDefined();
    await saveBtn!.trigger("click");
    await flushPromises();

    expect(platformMock.storeVaultSecret).toHaveBeenCalledWith("ai/cloud_api_key", "sk-secret-value");
    expect((wrapper.find("#cloud-api-key").element as HTMLInputElement).value).toBe("");
    expect(gatewayMock.updateConfig).toHaveBeenCalledTimes(1);
    expect(toastMock.success).toHaveBeenCalledWith("ai_saved");
    expect(wrapper.text()).toContain("ai_saved");

    vi.advanceTimersByTime(3000);
    await nextTick();
    expect(wrapper.find(".save-message").exists()).toBe(false);

    // Save failure branch
    await wrapper.find("#cloud-api-key").setValue("sk-fail");
    platformMock.storeVaultSecret.mockRejectedValueOnce(new Error("vault locked"));
    await saveBtn!.trigger("click");
    await flushPromises();

    expect(toastMock.error).toHaveBeenCalled();
    expect(wrapper.text()).toContain("Không thể lưu secret:");
    wrapper.unmount();
  });
});
