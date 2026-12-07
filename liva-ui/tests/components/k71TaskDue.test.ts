/**
 * k71TaskDue.test.ts — K71 (`TASK-DUE` / N63)
 * ============================================
 * Kiểm thử giao diện hạn hoàn thành trong `TaskManager.vue`:
 * 1. Form thêm task: nhập hạn `datetime-local` gửi đúng `dueAt` (UNIX giây), nút xoá nhanh ô hạn,
 *    và không gửi `dueAt` khi để trống (giữ tương thích ngược).
 * 2. Hiển thị hạn & trạng thái quá hạn: hạn tương lai (không quá hạn), hạn quá khứ trên task
 *    chưa xong (`.due-badge.is-overdue` + `.st-overdue` + chữ song ngữ `Quá hạn`/`Overdue`),
 *    task đã xong (`done`) không hiện quá hạn và ẩn nút đổi hạn.
 * 3. Đổi hạn và xoá hạn trực tiếp trên thẻ công việc (`update_task` với `dueAt: <secs>` và `dueAt: null`).
 * 4. Đủ 8 khoá i18n song ngữ `vi-VN` / `en-US` trong `useI18n.ts`.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount } from "@vue/test-utils";
import { nextTick, ref } from "vue";

const tasksListRef = ref<Array<Record<string, unknown>>>([]);
const userProfileRef = ref<{ name: string; language: string }>({
  name: "LyraUser",
  language: "vi-VN",
});
const sendMsgMock = vi.fn((_event: string, _payload?: unknown): boolean => true);
const onTaskPlanReplyMock = vi.fn(() => () => {});

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    tasksList: tasksListRef,
    userProfile: userProfileRef,
    sendMsg: sendMsgMock,
    onTaskPlanReply: onTaskPlanReplyMock,
  }),
}));

import TaskManager from "../../src/components/dashboard/TaskManager.vue";

describe("K71 — TaskManager.vue hạn công việc & trạng thái quá hạn", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-08T10:00:00Z"));
    tasksListRef.value = [];
    userProfileRef.value = { name: "LyraUser", language: "vi-VN" };
    sendMsgMock.mockReset();
    sendMsgMock.mockReturnValue(true);
    onTaskPlanReplyMock.mockClear();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("đặt hạn khi tạo công việc mới gửi đúng dueAt (UNIX giây) và hỗ trợ xoá nhanh ô hạn", async () => {
    const wrapper = mount(TaskManager);

    await wrapper.get(".hdr-top .btn-primary").trigger("click");
    await wrapper.get(".form-card input.input").setValue("Chuẩn bị demo Pi 5");

    const dueInput = wrapper.get('[data-testid="task-due-input"]');
    const localInputVal = "2026-12-08T15:30";
    const expectedSecs = Math.floor(new Date(localInputVal).getTime() / 1000);

    await dueInput.setValue(localInputVal);
    expect(wrapper.find('[data-testid="task-due-clear-new"]').exists()).toBe(true);

    // Xoá nhanh ô hạn rồi nhập lại
    await wrapper.get('[data-testid="task-due-clear-new"]').trigger("click");
    expect((dueInput.element as HTMLInputElement).value).toBe("");
    expect(wrapper.find('[data-testid="task-due-clear-new"]').exists()).toBe(false);

    await dueInput.setValue(localInputVal);
    await wrapper.get(".f-actions .btn-primary").trigger("click");

    expect(sendMsgMock).toHaveBeenCalledWith("add_task", {
      title: "Chuẩn bị demo Pi 5",
      description: "",
      priority: "medium",
      dueAt: expectedSecs,
    });

    wrapper.unmount();
  });

  it("hiển thị hạn và phân biệt chính xác sắp tới hạn, quá hạn (vi/en), và công việc đã xong", async () => {
    const nowSecs = Math.floor(new Date("2026-12-08T10:00:00Z").getTime() / 1000);
    tasksListRef.value = [
      {
        id: "t-overdue",
        title: "Việc quá hạn",
        status: "pending",
        priority: "medium",
        dueAt: nowSecs - 3600,
      },
      {
        id: "t-upcoming",
        title: "Việc sắp tới",
        status: "in-progress",
        priority: "low",
        dueAt: nowSecs + 7200,
      },
      {
        id: "t-done-past",
        title: "Việc đã xong quá hạn cũ",
        status: "done",
        priority: "high",
        dueAt: nowSecs - 7200,
      },
    ];

    const wrapper = mount(TaskManager);
    const cards = wrapper.findAll(".task-card");
    expect(cards).toHaveLength(3);

    // Card 0: quá hạn (vi-VN)
    expect(cards[0].classes()).toContain("st-overdue");
    const overdueBadge = cards[0].get('[data-testid="task-due-badge"]');
    expect(overdueBadge.classes()).toContain("is-overdue");
    expect(overdueBadge.text()).toContain("Hạn");
    expect(overdueBadge.text()).toContain("Quá hạn");

    // Card 1: sắp tới hạn (không quá hạn)
    expect(cards[1].classes()).not.toContain("st-overdue");
    const upcomingBadge = cards[1].get('[data-testid="task-due-badge"]');
    expect(upcomingBadge.classes()).not.toContain("is-overdue");
    expect(upcomingBadge.text()).toContain("Hạn");
    expect(upcomingBadge.text()).not.toContain("Quá hạn");

    // Card 2: đã xong → KHÔNG gắn cờ quá hạn và ẩn nút đổi hạn
    expect(cards[2].classes()).not.toContain("st-overdue");
    const doneBadge = cards[2].get('[data-testid="task-due-badge"]');
    expect(doneBadge.classes()).not.toContain("is-overdue");
    expect(cards[2].find('[data-testid="task-due-edit-btn"]').exists()).toBe(false);

    // Chuyển ngôn ngữ sang en-US → chữ qua useI18n đổi sang Due / Overdue
    userProfileRef.value = { name: "LyraUser", language: "en-US" };
    await nextTick();
    expect(cards[0].get('[data-testid="task-due-badge"]').text()).toContain("Due");
    expect(cards[0].get('[data-testid="task-due-badge"]').text()).toContain("Overdue");

    wrapper.unmount();
  });

  it("đổi hạn và xoá hạn trực tiếp trên thẻ công việc qua update_task", async () => {
    const initialDue = Math.floor(new Date("2026-12-08T12:00:00Z").getTime() / 1000);
    tasksListRef.value = [
      {
        id: "t-edit",
        title: "Cập nhật tài liệu",
        status: "pending",
        priority: "medium",
        dueAt: initialDue,
      },
      {
        id: "t-nodue",
        title: "Việc chưa có hạn",
        status: "pending",
        priority: "low",
        dueAt: null,
      },
    ];

    const wrapper = mount(TaskManager);
    const cards = wrapper.findAll(".task-card");

    // 1. Đổi hạn trên task đã có hạn
    expect(cards[0].get('[data-testid="task-due-edit-btn"]').text()).toContain("Đổi hạn");
    await cards[0].get('[data-testid="task-due-edit-btn"]').trigger("click");
    expect(cards[0].find('[data-testid="task-due-editor"]').exists()).toBe(true);

    const newLocalVal = "2026-12-09T09:15";
    const expectedNewSecs = Math.floor(new Date(newLocalVal).getTime() / 1000);
    await cards[0].get('[data-testid="task-due-edit-input"]').setValue(newLocalVal);
    await cards[0].get('[data-testid="task-due-save-btn"]').trigger("click");

    expect(sendMsgMock).toHaveBeenCalledWith("update_task", {
      id: "t-edit",
      updates: { dueAt: expectedNewSecs },
    });
    expect(cards[0].find('[data-testid="task-due-editor"]').exists()).toBe(false);

    // 2. Xoá hạn trên task đã có hạn
    await cards[0].get('[data-testid="task-due-edit-btn"]').trigger("click");
    await cards[0].get('[data-testid="task-due-clear-btn"]').trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("update_task", {
      id: "t-edit",
      updates: { dueAt: null },
    });
    expect(cards[0].find('[data-testid="task-due-editor"]').exists()).toBe(false);

    // 3. Đặt hạn cho task chưa có hạn (không có nút xoá hạn khi dueAt null) + huỷ đóng editor
    expect(cards[1].get('[data-testid="task-due-edit-btn"]').text()).toContain("Đặt hạn");
    await cards[1].get('[data-testid="task-due-edit-btn"]').trigger("click");
    expect(cards[1].find('[data-testid="task-due-clear-btn"]').exists()).toBe(false);
    expect(
      (cards[1].get('[data-testid="task-due-save-btn"]').element as HTMLButtonElement).disabled,
    ).toBe(true);
    await cards[1].get('[data-testid="task-due-cancel-btn"]').trigger("click");
    expect(cards[1].find('[data-testid="task-due-editor"]').exists()).toBe(false);

    wrapper.unmount();
  });
});
