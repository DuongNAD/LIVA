import { defineComponent, h, KeepAlive, nextTick, ref } from "vue";
import { flushPromises, mount } from "@vue/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  MemoryEventItem,
  MemoryFactItem,
  MemoryL0Item,
  MemoryVectorItem,
} from "../../src/composables/useGateway";

const isConnectedRef = ref(true);
const currentLangRef = ref("vi-VN");
const sendMsgMock = vi.fn();
let registeredMemoryCb: (() => void) | null = null;
const onMemoryUpdatedMock = vi.fn((cb: () => void) => {
  registeredMemoryCb = cb;
});
const offMemoryUpdatedMock = vi.fn(() => {
  registeredMemoryCb = null;
});

const memoryDataRef = ref<{
  l0?: MemoryL0Item[];
  l0_5?: string;
  facts?: MemoryFactItem[];
  events?: MemoryEventItem[];
  vectors?: MemoryVectorItem[];
}>({
  l0: [],
  l0_5: "",
  facts: [],
  events: [],
  vectors: [],
});

const relaunchMock = vi.fn();

vi.mock("@tauri-apps/plugin-process", () => ({
  relaunch: (...args: unknown[]) => relaunchMock(...args),
}));

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    isConnected: isConnectedRef,
    memoryData: memoryDataRef,
    sendMsg: sendMsgMock,
    onMemoryUpdated: onMemoryUpdatedMock,
    offMemoryUpdated: offMemoryUpdatedMock,
  }),
}));

vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    currentLang: currentLangRef,
    t: (k: string) => k,
  }),
}));

import MemoryViewer from "../../src/components/dashboard/MemoryViewer.vue";

function mountInKeepAlive() {
  const active = ref(true);
  const Host = defineComponent({
    setup() {
      return () => h(KeepAlive, null, { default: () => (active.value ? h(MemoryViewer) : null) });
    },
  });
  const wrapper = mount(Host);
  return { wrapper, active };
}

describe("MemoryViewer.vue — D30 branch coverage (tabs, filters, locks, restart, i18n, KeepAlive)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    isConnectedRef.value = true;
    currentLangRef.value = "vi-VN";
    registeredMemoryCb = null;
    memoryDataRef.value = {
      l0: [],
      l0_5: "",
      facts: [],
      events: [],
      vectors: [],
    };
    relaunchMock.mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("lọc facts, chặn xoá ký ức đang khoá, xác nhận/huỷ xoá ký ức mở ở cả VI lẫn EN", async () => {
    const confirmSpy = vi.spyOn(window, "confirm");
    memoryDataRef.value = {
      l0: [],
      l0_5: "",
      facts: [
        {
          key: "user_city",
          value: "Đà Nẵng",
          category: "profile",
          memoryStrength: 0.85,
          importance: 0.9,
          source: "chat",
          createdAt: "2026-12-01T10:00:00Z",
        },
        {
          key: "hobby_mid",
          value: "Cờ vua",
          category: "",
          memoryStrength: 0.5,
          importance: 0.4,
          source: "chat",
          createdAt: "",
        },
        {
          key: "secret_locked",
          value: "",
          category: "vault",
          memoryStrength: 0.2,
          importance: 0,
          source: "encrypted",
          createdAt: "",
          locked: true,
        },
        // Mục thiếu key bị lọc ra khỏi filteredFacts
        { key: "", value: "invalid", memoryStrength: 1, importance: 0.5, source: "x", createdAt: "" },
      ] as MemoryFactItem[],
      events: [],
      vectors: [],
    };

    const { wrapper } = mountInKeepAlive();
    await nextTick();

    // Banner khoá hiện 1 ký ức khoá (VI)
    expect(wrapper.get(".locked-banner").text()).toContain("1 ký ức không mở được");
    expect(wrapper.findAll(".fact-card")).toHaveLength(3);
    // Kiểm tra màu độ bền trí nhớ >= 0.7 (xanh), >= 0.4 (vàng), < 0.4 (đỏ) và thiếu category -> "Chung"
    const fills = wrapper.findAll(".meter-bar-fill");
    expect(fills[0].attributes("style")).toContain("rgb(16, 185, 129)");
    expect(fills[1].attributes("style")).toContain("rgb(245, 158, 11)");
    expect(fills[2].attributes("style")).toContain("rgb(239, 68, 68)");
    expect(wrapper.findAll(".fact-category")[1].text()).toBe("Chung");

    // Gọi delete trên ký ức khoá: nút bị disabled trên DOM, và kể cả khi gỡ thuộc tính disabled
    // để kích thẳng handler deleteFact() thì chốt ở MemoryViewer.vue vẫn chặn xác nhận 2 bước & sendMsg
    const deleteBtns = wrapper.findAll(".btn-delete");
    expect(deleteBtns[2].attributes("disabled")).toBeDefined();
    deleteBtns[2].element.removeAttribute("disabled");
    await deleteBtns[2].trigger("click");
    expect(confirmSpy).not.toHaveBeenCalled();
    expect(wrapper.find('[data-testid="delete-fact-confirm-box"]').exists()).toBe(false);
    expect(sendMsgMock).not.toHaveBeenCalledWith("delete_memory_fact", expect.anything());

    // Xoá 2 bước (không dùng window.confirm): bước 1 mở hộp xác nhận VI, bấm Huỷ -> không gửi IPC
    await deleteBtns[0].trigger("click");
    await nextTick();
    expect(confirmSpy).not.toHaveBeenCalled();
    expect(wrapper.get('[data-testid="delete-fact-confirm-box"]').text()).toContain("Xác nhận xoá");
    await wrapper.get('[data-testid="btn-cancel-delete-fact"]').trigger("click");
    await nextTick();
    expect(wrapper.find('[data-testid="delete-fact-confirm-box"]').exists()).toBe(false);
    expect(sendMsgMock).not.toHaveBeenCalledWith("delete_memory_fact", expect.anything());

    // Chuyển EN + xác nhận xoá 2 bước -> gửi delete_memory_fact đúng key, không gọi window.confirm
    currentLangRef.value = "en-US";
    await nextTick();
    expect(wrapper.get(".locked-banner").text()).toContain("1 memories can't be decrypted");
    expect(wrapper.findAll(".fact-category")[1].text()).toBe("General");

    await wrapper.findAll(".btn-delete")[0].trigger("click");
    await nextTick();
    expect(wrapper.get('[data-testid="delete-fact-confirm-box"]').text()).toContain("Confirm deleting");
    await wrapper.get('[data-testid="btn-confirm-delete-fact"]').trigger("click");
    await flushPromises();
    expect(confirmSpy).not.toHaveBeenCalled();
    expect(sendMsgMock).toHaveBeenCalledWith("delete_memory_fact", { key: "user_city" });

    // Lọc theo từ khoá khớp category / value và khớp rỗng
    const input = wrapper.get(".search-input");
    await input.setValue("cờ vua");
    expect(wrapper.findAll(".fact-card")).toHaveLength(1);
    await input.setValue("khong-ton-tai-xyz");
    expect(wrapper.findAll(".fact-card")).toHaveLength(0);
    expect(wrapper.get(".empty-state").text()).toContain("No structured facts found");

    currentLangRef.value = "vi-VN";
    await nextTick();
    expect(wrapper.get(".empty-state").text()).toContain("Không tìm thấy sự thật nào");
    wrapper.unmount();
  });

  it("chuyển đủ 4 tab còn lại (l0, l0_5, events, vectors), kiểm lọc, kích thước KB/B và empty state cả VI/EN", async () => {
    const bigSession = "A".repeat(1500);
    memoryDataRef.value = {
      l0: [
        { role: "user", content: "Chào Lyra", timestamp: 1_764_660_000_000 },
        { role: "", content: "Tin hệ thống", timestamp: 0 },
      ] as MemoryL0Item[],
      l0_5: "short",
      facts: [],
      events: [
        {
          eventId: "ev-1",
          domain: "work",
          category: "planning",
          timestamp: 1_764_660_000_000,
          rawUserMsg: "Lên lịch họp sáng mai",
          rawAiReply: "Đã ghi nhận lịch họp",
          consolidationStatus: "consolidated",
          phi: { facts: ["Họp sáng mai"], entities: ["Calendar"] },
          psi: { sentiment: "positive", intent: "schedule", relational: "helpful" },
          traceKeywords: ["meeting"],
        },
        {
          eventId: "ev-2",
          domain: "personal",
          category: "chat",
          timestamp: 0,
          rawUserMsg: "Chào buổi tối",
          rawAiReply: "Chào bạn",
          phi: { facts: [], entities: [] },
          psi: {},
          traceKeywords: [],
        },
      ] as unknown as MemoryEventItem[],
      vectors: [
        {
          vecId: "v-1",
          type: "episode",
          domain: "tech",
          category: "rust",
          content: "Tối ưu SQLite WAL cho LIVA",
          traceKeywords: ["sqlite", "wal"],
        },
      ] as unknown as MemoryVectorItem[],
    };

    const { wrapper } = mountInKeepAlive();
    await nextTick();

    // Tab L0: hiện 2 tin, lọc theo role/content, rồi lọc rỗng (VI + EN)
    const tabBtns = wrapper.findAll(".tab-btn");
    await tabBtns[0].trigger("click"); // l0
    expect(wrapper.findAll(".l0-message-card")).toHaveLength(2);
    expect(wrapper.findAll(".msg-role-badge")[1].text()).toBe("SYSTEM");
    expect(wrapper.findAll(".msg-time")[1].text()).toBe("—");
    await wrapper.get(".search-input").setValue("lyra");
    expect(wrapper.findAll(".l0-message-card")).toHaveLength(1);
    await wrapper.get(".search-input").setValue("khong-co");
    expect(wrapper.get(".empty-state").text()).toContain("RAM");
    currentLangRef.value = "en-US";
    await nextTick();
    expect(wrapper.get(".empty-state").text()).toContain("No messages in active RAM");

    // Tab L0.5: kiểm đủ 3 trạng thái size (<1024 B, >=1024 KB, và rỗng "--" chưa nối dây VI/EN)
    currentLangRef.value = "vi-VN";
    await tabBtns[1].trigger("click"); // l0_5
    expect(wrapper.get(".markdown-code").text()).toBe("short");
    expect(wrapper.text()).toContain("5 B");

    memoryDataRef.value = { ...memoryDataRef.value, l0_5: bigSession };
    await nextTick();
    expect(wrapper.text()).toContain("1.5 KB");

    memoryDataRef.value = { ...memoryDataRef.value, l0_5: "" };
    await nextTick();
    expect(wrapper.get(".chua-noi-day-note").text()).toContain("Tầng này chưa có gì ghi vào");
    currentLangRef.value = "en-US";
    await nextTick();
    expect(wrapper.get(".chua-noi-day-note").text()).toContain("Nothing writes to this tier yet");

    // Tab Events: hiện cả event có phi/psi lẫn event trống phi/psi, lọc theo intent & lọc rỗng
    currentLangRef.value = "vi-VN";
    await tabBtns[3].trigger("click"); // events
    expect(wrapper.findAll(".timeline-item")).toHaveLength(2);
    expect(wrapper.text()).toContain("Họp sáng mai");
    expect(wrapper.text()).toContain("Không có dữ liệu sự kiện cụ thể");
    await wrapper.get(".search-input").setValue("schedule");
    expect(wrapper.findAll(".timeline-item")).toHaveLength(1);
    await wrapper.get(".search-input").setValue("none-match");
    expect(wrapper.get(".empty-state").text()).toContain("Không có sự kiện nhận thức");
    currentLangRef.value = "en-US";
    await nextTick();
    expect(wrapper.get(".empty-state").text()).toContain("No cognitive event telemetry");
    await wrapper.get(".search-input").setValue("");
    expect(wrapper.text()).toContain("No core facts extracted");

    // Tab Vectors: hiện 1 vector, lọc theo domain/content, lọc rỗng VI/EN (index 2: l0, l0_5, vectors, events, facts)
    await tabBtns[2].trigger("click"); // vectors
    expect(wrapper.findAll(".vector-card")).toHaveLength(1);
    await wrapper.get(".search-input").setValue("sqlite");
    expect(wrapper.findAll(".vector-card")).toHaveLength(1);
    await wrapper.get(".search-input").setValue("no-vec");
    expect(wrapper.get(".empty-state").text()).toContain("No semantic vectors cached");
    currentLangRef.value = "vi-VN";
    await nextTick();
    expect(wrapper.get(".empty-state").text()).toContain("Không có dữ liệu vector");

    wrapper.unmount();
  });

  it("refresh/consolidate khi mất nối bị bỏ qua, khi nối chạy đúng, KeepAlive huỷ listener và khoiDongLai 2 bước + báo lỗi trình duyệt", async () => {
    const { wrapper, active } = mountInKeepAlive();
    await nextTick();

    // onActivated gọi refreshMemory + đăng ký onMemoryUpdated
    expect(sendMsgMock).toHaveBeenCalledWith("get_memory_data");
    expect(onMemoryUpdatedMock).toHaveBeenCalledTimes(1);

    // Hết 600 ms thì isRefreshing chuyển từ true về false trên header
    const header = wrapper.findComponent({ name: "MemoryViewerHeader" });
    expect(header.props("isRefreshing")).toBe(true);
    vi.advanceTimersByTime(600);
    await nextTick();
    expect(header.props("isRefreshing")).toBe(false);

    // Bấm consolidate 2 lần liên tiếp -> chỉ gửi 1 lần khi đang consolidating
    sendMsgMock.mockClear();
    header.vm.$emit("consolidate");
    header.vm.$emit("consolidate");
    expect(sendMsgMock).toHaveBeenCalledTimes(1);
    expect(sendMsgMock).toHaveBeenCalledWith("consolidate_memory", { force: true });

    // Callback onMemoryUpdated dừng consolidating và gọi refreshMemory
    registeredMemoryCb?.();
    expect(sendMsgMock).toHaveBeenCalledWith("get_memory_data");

    // Consolidate hết 12s tự refresh lại
    sendMsgMock.mockClear();
    header.vm.$emit("consolidate");
    vi.advanceTimersByTime(12_000);
    expect(sendMsgMock).toHaveBeenCalledWith("get_memory_data");

    // Mất kết nối -> refresh và consolidate đều không gửi lệnh
    isConnectedRef.value = false;
    sendMsgMock.mockClear();
    header.vm.$emit("refresh");
    header.vm.$emit("consolidate");
    expect(sendMsgMock).not.toHaveBeenCalled();

    // Khởi động lại 2 bước: bấm lần 1 bật xác nhận -> quá 5s tự tắt
    header.vm.$emit("restart");
    await nextTick();
    expect(header.props("isRestartArmed")).toBe(true);
    vi.advanceTimersByTime(5000);
    await nextTick();
    expect(header.props("isRestartArmed")).toBe(false);

    // Bấm 2 lần liên tiếp khi relaunch() thất bại (trình duyệt) -> báo lỗi VI rồi EN
    relaunchMock.mockRejectedValueOnce(new Error("no tauri"));
    header.vm.$emit("restart");
    await nextTick();
    header.vm.$emit("restart");
    await flushPromises();
    expect(relaunchMock).toHaveBeenCalledTimes(1);
    expect(header.props("restartError")).toContain("Chỉ khởi động lại được");
    expect(header.props("isRestarting")).toBe(false);

    currentLangRef.value = "en-US";
    relaunchMock.mockRejectedValueOnce(new Error("no tauri"));
    header.vm.$emit("restart");
    await nextTick();
    header.vm.$emit("restart");
    await flushPromises();
    expect(header.props("restartError")).toContain("Restart only works inside the desktop app");

    // Đếm sự kiện mới sau khi mốc ban đầu là null -> nhận mảng mới
    memoryDataRef.value = { ...memoryDataRef.value, events: [{ eventId: "a" } as MemoryEventItem] };
    await nextTick();
    expect(header.props("recentMemories")).toBe(1);

    // Deactivate KeepAlive -> gọi offMemoryUpdated
    active.value = false;
    await nextTick();
    expect(offMemoryUpdatedMock).toHaveBeenCalledTimes(1);

    wrapper.unmount();
  });
});
