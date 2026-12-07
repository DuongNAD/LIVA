import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { ref, nextTick } from "vue";

const { dialogOpenMock, toastMock, gatewayMock } = vi.hoisted(() => ({
  dialogOpenMock: vi.fn(),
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
    t: (key: string, params?: Record<string, string>) =>
      params?.error ? `${key}:${params.error}` : key,
  }),
}));

import AISettings from "../../src/components/dashboard/AISettings.vue";

describe("AISettings.vue", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    configDataRef.value = {};
    gatewayMock.updateConfig.mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("mounts with empty config (requests get_config), disables Cloud API and unread inference sliders, and shows FBX limits", async () => {
    const wrapper = mount(AISettings, {
      props: { currentModelFormat: "fbx" },
    });
    await flushPromises();

    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("get_config");

    // Cloud API button is disabled with explanation
    const cloudBtn = wrapper.get('[data-testid="provider-cloud-btn"]');
    expect((cloudBtn.element as HTMLButtonElement).disabled).toBe(true);
    expect(wrapper.find('[data-testid="ai-cloud-unsupported-hint"]').exists()).toBe(true);
    await cloudBtn.trigger("click");
    expect(wrapper.find("#local-models-dir").exists()).toBe(true);
    expect(wrapper.find("#cloud-api-key").exists()).toBe(false);

    // Local button keeps local active
    await wrapper.get('[data-testid="provider-local-btn"]').trigger("click");
    expect(wrapper.find("#local-models-dir").exists()).toBe(true);

    // Unread inference sliders are disabled
    expect((wrapper.get("#temp-slider").element as HTMLInputElement).disabled).toBe(true);
    expect((wrapper.get("#max-tokens").element as HTMLInputElement).disabled).toBe(true);
    expect((wrapper.get("#top-p-slider").element as HTMLInputElement).disabled).toBe(true);

    wrapper.unmount();
  });

  it("hydrates local config without re-requesting get_config and warns if legacy config has provider=cloud", async () => {
    configDataRef.value = {
      ai: {
        provider: "cloud",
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
    expect(wrapper.find('[data-testid="ai-legacy-cloud-warning"]').exists()).toBe(true);
    expect((wrapper.find("#local-models-dir").element as HTMLInputElement).value).toBe("/models");
    expect((wrapper.find("#router-model").element as HTMLInputElement).value).toBe("r.gguf");
    expect((wrapper.find("#expert-model").element as HTMLInputElement).value).toBe("e.gguf");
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

  it("saves active local GGUF config only and surfaces updateConfig errors", async () => {
    configDataRef.value = {
      ai: {
        provider: "cloud",
        localModelsDir: "/models",
        routerModel: "r.gguf",
        expertModel: "e.gguf",
      },
    };
    const wrapper = mount(AISettings);
    await flushPromises();

    const saveBtn = wrapper.findAll("button").find((b) => b.text().includes("ai_save") || b.classes("btn-primary"));
    expect(saveBtn).toBeDefined();
    await saveBtn!.trigger("click");
    await flushPromises();

    expect(gatewayMock.updateConfig).toHaveBeenCalledWith({
      ai: {
        provider: "local",
        localModelsDir: "/models",
        routerModel: "r.gguf",
        expertModel: "e.gguf",
      },
    });
    expect(wrapper.find('[data-testid="ai-legacy-cloud-warning"]').exists()).toBe(false);
    expect(toastMock.success).toHaveBeenCalledWith("ai_saved");
    expect(wrapper.text()).toContain("ai_saved");

    vi.advanceTimersByTime(3000);
    await nextTick();
    expect(wrapper.find(".save-message").exists()).toBe(false);

    // Save failure branch
    gatewayMock.updateConfig.mockRejectedValueOnce(new Error("disk full"));
    await saveBtn!.trigger("click");
    await flushPromises();

    expect(toastMock.error).toHaveBeenCalledWith("ai_save_err:disk full");
    expect(wrapper.text()).toContain("ai_save_err:disk full");
    wrapper.unmount();
  });
});
