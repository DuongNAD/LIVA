import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { nextTick, ref } from "vue";
import type {
  MemoryFactItem,
  ProfileBlockPreview,
} from "../../src/composables/useGateway";

const isConnectedRef = ref(true);
const currentLangRef = ref("vi-VN");
const configDataRef = ref<Record<string, unknown>>({});
const userProfileRef = ref<Record<string, unknown> | null>({
  name: "Dương",
  birthYear: "2000",
  nationality: "Việt Nam",
  language: "vi-VN",
  hobbies: "Rust",
  preferences: "Friendly",
});
const memoryDataRef = ref<{
  l0: unknown[];
  l0_5: string;
  facts: MemoryFactItem[];
  events: unknown[];
  vectors: unknown[];
}>({
  l0: [],
  l0_5: "",
  facts: [],
  events: [],
  vectors: [],
});

const sendMsgMock = vi.fn();
const updateConfigMock = vi.fn();
const saveUserProfileMock = vi.fn();
const setMemoryFactMock = vi.fn();
const updateMemoryFactMock = vi.fn();
const deleteMemoryFactMock = vi.fn();
const previewProfileBlockMock = vi.fn();

const toastSuccessMock = vi.fn();
const toastErrorMock = vi.fn();

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    isConnected: isConnectedRef,
    configData: configDataRef,
    userProfile: userProfileRef,
    memoryData: memoryDataRef,
    observationConsent: ref({ granted: false, active: false, updatedAt: null }),
    sendMsg: sendMsgMock,
    updateConfig: updateConfigMock,
    saveUserProfile: saveUserProfileMock,
    setMemoryFact: setMemoryFactMock,
    updateMemoryFact: updateMemoryFactMock,
    deleteMemoryFact: deleteMemoryFactMock,
    previewProfileBlock: previewProfileBlockMock,
    onMemoryUpdated: vi.fn(),
    offMemoryUpdated: vi.fn(),
    onMemoryResetResult: vi.fn(),
    offMemoryResetResult: vi.fn(),
  }),
}));

vi.mock("../../src/composables/useI18n", async () => {
  const actual = await vi.importActual<typeof import("../../src/composables/useI18n")>(
    "../../src/composables/useI18n",
  );
  return {
    useI18n: () => {
      const i18n = actual.useI18n();
      return {
        ...i18n,
        currentLang: currentLangRef,
      };
    },
  };
});

vi.mock("../../src/composables/useToast", () => ({
  useToast: () => ({
    success: toastSuccessMock,
    error: toastErrorMock,
    info: vi.fn(),
  }),
}));

vi.mock("../../src/utils/logger", () => ({
  logger: { info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import MemoryViewer from "../../src/components/dashboard/MemoryViewer.vue";
import UserProfile from "../../src/components/dashboard/UserProfile.vue";
import SettingsView from "../../src/components/dashboard/SettingsView.vue";

describe("K57 PR 4 — Giao diện quản trị hồ sơ (MemoryViewer, UserProfile, SettingsView)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    isConnectedRef.value = true;
    currentLangRef.value = "vi-VN";
    configDataRef.value = {
      system: { geolocationEnabled: false },
      memory: { profileMode: "auto", autoExtractNoticeShown: false },
    };
    memoryDataRef.value = {
      l0: [],
      l0_5: "",
      facts: [
        {
          factId: "fact-1",
          key: "personal:user:works_at",
          predicate: "works_at",
          value: "Công ty Alpha",
          origin: "inferred",
          category: "work",
          inPromptProfile: true,
          supersededCount: 1,
          memoryStrength: 0.9,
          importance: 0.8,
          source: "inferred",
          createdAt: "2026-12-07T06:00:00Z",
        },
        {
          factId: "fact-2",
          key: "personal:user:name",
          predicate: "name",
          value: "Dương",
          origin: "user_edited",
          category: "profile",
          inPromptProfile: true,
          supersededCount: 0,
          memoryStrength: 1.0,
          importance: 1.0,
          source: "user_edited",
          createdAt: "2026-12-07T06:00:00Z",
        },
        {
          factId: "fact-3",
          key: "personal:user:preference:ca_phe",
          predicate: "preference:ca_phe",
          value: "Cà phê sữa đá",
          origin: "explicit",
          category: "preference",
          inPromptProfile: true,
          supersededCount: 0,
          memoryStrength: 0.95,
          importance: 0.7,
          source: "explicit",
          createdAt: "2026-12-07T06:00:00Z",
        },
        {
          factId: "fact-4",
          key: "personal:user:secret_locked",
          predicate: "secret_locked",
          value: "",
          origin: "explicit",
          category: "vault",
          inPromptProfile: false,
          locked: true,
          memoryStrength: 0.5,
          importance: 0.5,
          source: "encrypted",
          createdAt: "",
        },
      ],
      events: [],
      vectors: [],
    };
    setMemoryFactMock.mockResolvedValue({ success: true, factId: "fact-new" });
    updateMemoryFactMock.mockResolvedValue({ success: true, factId: "fact-1b" });
    deleteMemoryFactMock.mockResolvedValue({ success: true, deletedFacts: 1 });
    previewProfileBlockMock.mockResolvedValue({
      block: "<user_profile>\n- Tên: Dương [bạn tự sửa]\n</user_profile>",
      entryCount: 1,
      truncatedEntries: 0,
      charCount: 57,
      maxChars: 800,
      estimatedTokens: 19,
      blake3Hash: "abc123",
    } satisfies ProfileBlockPreview);
    updateConfigMock.mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("hiển thị badge origin cả VI và EN, lọc nhanh theo nguồn gốc / prompt / khoá", async () => {
    const wrapper = mount(MemoryViewer);
    await nextTick();

    const badgesVi = wrapper.findAll('[data-testid="fact-origin-badge"]').map((n) => n.text());
    expect(badgesVi).toEqual(["Lyra tự rút ra", "Bạn tự sửa", "Bạn bảo nhớ", "Bạn bảo nhớ"]);
    expect(wrapper.findAll('[data-testid="fact-in-prompt-badge"]')).toHaveLength(3);
    expect(wrapper.get('[data-testid="fact-history-badge"]').text()).toContain("1 lần");

    // Đổi sang en-US
    currentLangRef.value = "en-US";
    await nextTick();
    const badgesEn = wrapper.findAll('[data-testid="fact-origin-badge"]').map((n) => n.text());
    expect(badgesEn).toEqual([
      "Inferred by Lyra",
      "Edited by you",
      "You asked to remember",
      "You asked to remember",
    ]);

    // Bộ lọc nhanh
    await wrapper.get('[data-testid="filter-pill-inferred"]').trigger("click");
    expect(wrapper.findAll(".fact-card")).toHaveLength(1);
    expect(wrapper.text()).toContain("Công ty Alpha");

    await wrapper.get('[data-testid="filter-pill-in_prompt"]').trigger("click");
    expect(wrapper.findAll(".fact-card")).toHaveLength(3);

    await wrapper.get('[data-testid="filter-pill-locked"]').trigger("click");
    expect(wrapper.findAll(".fact-card")).toHaveLength(1);

    await wrapper.get('[data-testid="filter-pill-all"]').trigger("click");
    expect(wrapper.findAll(".fact-card")).toHaveLength(4);
    wrapper.unmount();
  });

  it("thêm ghi nhớ, sửa inline gọi memory:update_fact, xoá 2 bước không gọi window.confirm, và xem trước <user_profile>", async () => {
    const confirmSpy = vi.spyOn(window, "confirm");
    const wrapper = mount(MemoryViewer);
    await nextTick();

    // 1. Thêm ghi nhớ -> gọi setMemoryFact với origin = user_edited
    await wrapper.get('[data-testid="toggle-add-fact-btn"]').trigger("click");
    await wrapper.get('[data-testid="add-fact-predicate"]').setValue("lives_in");
    await wrapper.get('[data-testid="add-fact-value"]').setValue("Đà Nẵng");
    await wrapper.get('[data-testid="btn-submit-add-fact"]').trigger("click");
    await flushPromises();
    expect(setMemoryFactMock).toHaveBeenCalledWith(
      expect.objectContaining({
        predicate: "lives_in",
        value: "Đà Nẵng",
        scope: "personal",
        origin: "user_edited",
      }),
    );

    // 2. Sửa inline fact 1 -> gọi updateMemoryFact (fact khoá phải disabled)
    const editBtns = wrapper.findAll('[data-testid="btn-edit-fact"]');
    expect(editBtns[3].attributes("disabled")).toBeDefined();
    await editBtns[0].trigger("click");
    await nextTick();
    await wrapper.get('[data-testid="edit-fact-input"]').setValue("Công ty Beta");
    await wrapper.get('[data-testid="btn-save-edit-fact"]').trigger("click");
    await flushPromises();
    expect(updateMemoryFactMock).toHaveBeenCalledWith({
      factId: "fact-1",
      key: "personal:user:works_at",
      value: "Công ty Beta",
    });

    // 3. Xoá 2 bước KHÔNG gọi window.confirm
    const deleteBtns = wrapper.findAll(".btn-delete");
    await deleteBtns[0].trigger("click");
    await nextTick();
    expect(confirmSpy).not.toHaveBeenCalled();
    expect(deleteMemoryFactMock).not.toHaveBeenCalled();
    await wrapper.get('[data-testid="btn-confirm-delete-fact"]').trigger("click");
    await flushPromises();
    expect(confirmSpy).not.toHaveBeenCalled();
    expect(deleteMemoryFactMock).toHaveBeenCalledWith({
      key: "personal:user:works_at",
      factId: "fact-1",
    });

    // 4. Xem trước khối <user_profile> gọi memory:preview_profile_block
    await wrapper.get('[data-testid="btn-preview-profile"]').trigger("click");
    await flushPromises();
    expect(previewProfileBlockMock).toHaveBeenCalledTimes(1);
    expect(wrapper.get('[data-testid="profile-preview-block"]').text()).toContain("<user_profile>");
    expect(wrapper.get('[data-testid="profile-preview-stats"]').text()).toContain("57/800");
    wrapper.unmount();
  });

  it("UserProfile hiển thị thẻ tóm tắt tối đa 5 ký ức và phát sự kiện navigate('memory')", async () => {
    const wrapper = mount(UserProfile);
    await nextTick();

    const items = wrapper.findAll('[data-testid="profile-remembered-item"]');
    // 3 fact mở có inPromptProfile=true (fact khoá bị loại)
    expect(items).toHaveLength(3);
    expect(wrapper.get('[data-testid="profile-remembered-card"]').text()).toContain("Công ty Alpha");

    await wrapper.get('[data-testid="btn-manage-memory-from-profile"]').trigger("click");
    expect(wrapper.emitted("navigate")).toEqual([["memory"]]);
    wrapper.unmount();
  });

  it("SettingsView hiện thông báo lần đầu cho chế độ auto, xác nhận ẩn và lưu đổi chế độ + rollback khi lỗi", async () => {
    const wrapper = mount(SettingsView, {
      global: { stubs: { ObservationConsentPanel: true } },
    });
    await nextTick();

    // Mặc định auto & autoExtractNoticeShown = false -> hiện banner lần đầu
    expect(wrapper.find('[data-testid="profile-memory-first-notice"]').exists()).toBe(true);
    expect(
      (wrapper.get('[data-testid="profile-memory-mode-select"]').element as HTMLSelectElement).value,
    ).toBe("auto");

    // Bấm "Đã hiểu" -> lưu autoExtractNoticeShown: true và ẩn banner
    await wrapper.get('[data-testid="btn-dismiss-profile-notice"]').trigger("click");
    await flushPromises();
    expect(updateConfigMock).toHaveBeenLastCalledWith({
      memory: { profileMode: "auto", autoExtractNoticeShown: true },
    });
    expect(wrapper.find('[data-testid="profile-memory-first-notice"]').exists()).toBe(false);

    // Đổi sang explicit_only -> lưu thành công
    await wrapper.get('[data-testid="profile-memory-mode-select"]').setValue("explicit_only");
    await flushPromises();
    expect(updateConfigMock).toHaveBeenLastCalledWith({
      memory: { profileMode: "explicit_only", autoExtractNoticeShown: true },
    });

    // Lỗi khi đổi sang off -> rollback về explicit_only
    updateConfigMock.mockRejectedValueOnce(new Error("disk read-only"));
    await wrapper.get('[data-testid="profile-memory-mode-select"]').setValue("off");
    await flushPromises();
    expect(
      (wrapper.get('[data-testid="profile-memory-mode-select"]').element as HTMLSelectElement).value,
    ).toBe("explicit_only");
    expect(toastErrorMock).toHaveBeenCalled();
    wrapper.unmount();
  });
});
