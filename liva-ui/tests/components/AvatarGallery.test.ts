import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { ref, nextTick } from "vue";

const { dialogOpenMock, detectOptimalEngineMock, loggerErrorMock, gatewayMock } = vi.hoisted(() => ({
  dialogOpenMock: vi.fn(),
  detectOptimalEngineMock: vi.fn(() => "3D"),
  loggerErrorMock: vi.fn(),
  gatewayMock: {
    configData: null as unknown,
    avatarModels3D: null as unknown,
    avatarModels2D: null as unknown,
    sendMsg: vi.fn(),
    updateConfig: vi.fn(),
  },
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: dialogOpenMock,
}));

vi.mock("../../src/utils/HardwareDetector", () => ({
  detectOptimalEngine: detectOptimalEngineMock,
}));

vi.mock("../../src/utils/logger", () => ({
  logger: {
    info: vi.fn(),
    warn: vi.fn(),
    debug: vi.fn(),
    error: loggerErrorMock,
  },
}));

const configDataRef = ref<Record<string, unknown>>({});
const avatarModels3DRef = ref<Record<string, unknown>[]>([]);
const avatarModels2DRef = ref<Record<string, unknown>[]>([]);
gatewayMock.configData = configDataRef;
gatewayMock.avatarModels3D = avatarModels3DRef;
gatewayMock.avatarModels2D = avatarModels2DRef;

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => gatewayMock,
}));

vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}));

import AvatarGallery from "../../src/components/dashboard/AvatarGallery.vue";

describe("AvatarGallery.vue", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    configDataRef.value = {
      avatar: { engineMode: "auto", activeType: "3d" },
      ui: { activeModel: { filename: "custom/hero.vrm" } },
    };
    avatarModels3DRef.value = [
      { name: "Hero", filename: "custom/hero.vrm", size: "12 MB", isActive: true, format: "vrm" },
      { filename: "flat-bot.fbx", format: "fbx" },
    ];
    avatarModels2DRef.value = [
      { name: "Hime", filename: "live2d/hime.json", size: "4 MB", isActive: false },
    ];
    detectOptimalEngineMock.mockReturnValue("3D");
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("mounts, requests models/config, renders 3D models & active banner, and switches tabs/modes", async () => {
    const wrapper = mount(AvatarGallery);
    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("get_avatar_models");
    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("get_config");
    await nextTick();
    expect(wrapper.find(".loading-bar-container").exists()).toBe(true);

    vi.advanceTimersByTime(400);
    await nextTick();
    expect(wrapper.find(".loading-bar-container").exists()).toBe(false);

    // Sync via watchers when gateway updates
    avatarModels3DRef.value = [...avatarModels3DRef.value];
    avatarModels2DRef.value = [...avatarModels2DRef.value];
    await nextTick();

    expect(wrapper.find(".active-model-code").text()).toBe("custom/hero.vrm");
    expect(wrapper.text()).toContain("custom"); // resolveModelLabel folder branch
    expect(wrapper.text()).toContain("flat-bot.fbx");
    expect(wrapper.find(".badge-vrm").exists()).toBe(true);
    expect(wrapper.find(".badge-fbx").exists()).toBe(true);

    // Switch engine mode to auto when HardwareDetector returns '2D'
    detectOptimalEngineMock.mockReturnValue("2D");
    const engineButtons = wrapper.findAll(".engine-buttons button");
    await engineButtons[0].trigger("click");
    expect(gatewayMock.updateConfig).toHaveBeenCalledWith({
      avatar: { engineMode: "auto", activeType: "2d" },
      ui: { avatarMode: "auto" },
    });
    // In 2D tab, default Pio model should be prepended alongside Hime
    expect(wrapper.text()).toContain("pio/index.json");
    expect(wrapper.find(".badge-info").exists()).toBe(true);

    // Switch mode explicitly to 3D and 2D
    await engineButtons[1].trigger("click");
    expect(gatewayMock.updateConfig).toHaveBeenCalledWith({
      avatar: { engineMode: "2D", activeType: "2d" },
      ui: { avatarMode: "2D" },
    });
    await engineButtons[2].trigger("click");
    expect(gatewayMock.updateConfig).toHaveBeenCalledWith({
      avatar: { engineMode: "3D", activeType: "3d" },
      ui: { avatarMode: "3D" },
    });

    wrapper.unmount();
  });

  it("activates non-active model and prevents duplicate Pio when gateway already provides it", async () => {
    avatarModels2DRef.value = [
      { name: "Pio", filename: "pio/index.json", format: "live2d" },
    ];
    configDataRef.value = { avatar: { engineMode: "2D", activeType: "2d" } };

    const wrapper = mount(AvatarGallery);
    avatarModels2DRef.value = [{ name: "Pio", filename: "pio/index.json", format: "live2d" }];
    await nextTick();

    const pioCards = wrapper.findAll(".model-card").filter((c) => c.text().includes("pio/index.json"));
    expect(pioCards).toHaveLength(1);

    const selectBtn = wrapper.find(".model-actions .btn-primary");
    await selectBtn.trigger("click");
    expect(gatewayMock.updateConfig).toHaveBeenCalledTimes(1);
    wrapper.unmount();
  });

  it("handles triggerFolderPick: cancel, valid folder import, and dialog error", async () => {
    const wrapper = mount(AvatarGallery);
    const addCard = wrapper.find(".add-card");

    // 1. User cancels dialog
    dialogOpenMock.mockResolvedValueOnce(null);
    await addCard.trigger("click");
    await flushPromises();
    expect(gatewayMock.sendMsg).not.toHaveBeenCalledWith("import_avatar_folder", expect.anything());

    // 2. User selects folder
    dialogOpenMock.mockResolvedValueOnce("C:\\avatars\\pack");
    await addCard.trigger("click");
    await flushPromises();
    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("import_avatar_folder", {
      folderPath: "C:\\avatars\\pack",
    });
    gatewayMock.sendMsg.mockClear();
    vi.advanceTimersByTime(1000);
    await nextTick();
    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("get_avatar_models");
    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("get_config");

    // 3. Dialog rejects
    dialogOpenMock.mockRejectedValueOnce(new Error("tauri unavailable"));
    await addCard.trigger("click");
    await flushPromises();
    expect(loggerErrorMock).toHaveBeenCalled();
    expect(wrapper.text()).toContain("Chức năng import folder cần chạy trong Tauri Desktop.");

    wrapper.unmount();
  });

  it("handles deleteModel confirm=false, confirm=true, and gateway throw", async () => {
    const confirmSpy = vi.spyOn(window, "confirm");
    const wrapper = mount(AvatarGallery);
    avatarModels3DRef.value = [
      { name: "Hero", filename: "custom/hero.vrm", isActive: true, format: "vrm" },
      { name: "Bot", filename: "flat-bot.fbx", isActive: false, format: "fbx" },
    ];
    await nextTick();

    const delBtn = wrapper.find(".model-actions .btn-danger");
    expect(delBtn.exists()).toBe(true);

    // 1. User cancels confirm
    confirmSpy.mockReturnValueOnce(false);
    await delBtn.trigger("click");
    expect(gatewayMock.sendMsg).not.toHaveBeenCalledWith("delete_avatar_model", expect.anything());

    // 2. User confirms delete
    confirmSpy.mockReturnValueOnce(true);
    gatewayMock.sendMsg.mockClear();
    await delBtn.trigger("click");
    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("delete_avatar_model", { filename: "flat-bot.fbx" });
    vi.advanceTimersByTime(500);
    expect(gatewayMock.sendMsg).toHaveBeenCalledWith("get_avatar_models");

    // 3. sendMsg throws during delete
    confirmSpy.mockReturnValueOnce(true);
    gatewayMock.sendMsg.mockImplementationOnce(() => {
      throw new Error("delete failed");
    });
    await delBtn.trigger("click");
    expect(loggerErrorMock).toHaveBeenCalled();
    expect(wrapper.text()).toContain("Không thể xóa model.");

    wrapper.unmount();
  });

  it("opens VRoid Hub and Mixamo links in external window", async () => {
    const openSpy = vi.spyOn(window, "open").mockImplementation(() => null);
    const wrapper = mount(AvatarGallery);
    const links = wrapper.findAll(".quick-links button");

    await links[0].trigger("click");
    await links[1].trigger("click");

    expect(openSpy).toHaveBeenCalledWith("https://hub.vroid.com/", "_blank");
    expect(openSpy).toHaveBeenCalledWith("https://www.mixamo.com/", "_blank");
    wrapper.unmount();
  });
});
