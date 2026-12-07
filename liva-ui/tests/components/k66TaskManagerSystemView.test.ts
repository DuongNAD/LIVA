/**
 * k66TaskManagerSystemView.test.ts — K66 (`TEST-UI-TASKMANAGER-SYSTEMVIEW`)
 * =========================================================================
 * Bộ test toàn diện cho `TaskManager.vue` và `SystemView.vue` (chỉ viết test,
 * không sửa mã nguồn):
 * 1. `TaskManager.vue`: tạo (form + quickAdd), sửa/chuyển trạng thái (execute,
 *    complete), xoá (kể cả khi đang mở khung lập kế hoạch), lọc 4 trạng thái &
 *    trạng thái rỗng, chuẩn hoá status/priority/createdAt, khung chat lập kế hoạch
 *    nội bộ (gửi tin, nhận trả lời `done=false/true`, tự cuộn, đóng sau 3s),
 *    vòng đời `KeepAlive` (`onActivated`/`onDeactivated`), và xử lý lỗi IPC
 *    (`sendMsg` trả `false` hoặc không cập nhật `tasksList`).
 * 2. `SystemView.vue`: trạng thái mất kết nối (`isConnected=false`), đang tải /
 *    thiếu `healthChecks`, thiếu từng trường (`osStats`, `uptime`, `memoryUsage`,
 *    `rssMemory`, `engineMode`, `model`, `telemetry`, `preflightReport`), đầy đủ
 *    mọi trạng thái dịch vụ & ngưỡng điểm sức khoẻ (`Healthy`/`Degraded`/`Critical`),
 *    phần cứng GPU rời/onboard, nhật ký telemetry, và polling theo `KeepAlive`
 *    (`onActivated`/`onDeactivated`/`onUnmounted`).
 */
import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount } from "@vue/test-utils";
import { defineComponent, h, KeepAlive, nextTick, ref } from "vue";

type PlanReplyPayload = { taskId: string; message: string; done?: boolean };

const tasksListRef = ref<unknown>([]);
const isConnectedRef = ref(true);
const systemStatusRef = ref<Record<string, unknown> | null>(null);
const preflightReportRef = ref<{
  items: Array<{
    name: string;
    available: boolean | null;
    status: string;
    consequence?: string;
  }>;
} | null>(null);
const userProfileRef = ref({ name: "LyraUser", language: "vi-VN" });

const sendMsgMock = vi.fn((_event: string, _payload?: unknown): boolean => true);
let planReplyHandlers: Array<(payload: PlanReplyPayload) => void> = [];
const onTaskPlanReplyMock = vi.fn((cb: (payload: PlanReplyPayload) => void) => {
  planReplyHandlers.push(cb);
  return () => {
    planReplyHandlers = planReplyHandlers.filter((fn) => fn !== cb);
  };
});

const hardwareProfileMock = vi.fn(() => ({
  os: "Windows 11",
  cores: 14,
  ram: 32,
  gpu: "NVIDIA RTX 5060 Ti",
  isWeakGPU: false,
  webglVersion: "WebGL 2.0",
}));

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    tasksList: tasksListRef,
    isConnected: isConnectedRef,
    systemStatus: systemStatusRef,
    preflightReport: preflightReportRef,
    userProfile: userProfileRef,
    sendMsg: sendMsgMock,
    onTaskPlanReply: onTaskPlanReplyMock,
  }),
}));

vi.mock("../../src/utils/HardwareDetector", () => ({
  profileHardware: () => hardwareProfileMock(),
}));

import TaskManager from "../../src/components/dashboard/TaskManager.vue";
import SystemView from "../../src/components/dashboard/SystemView.vue";

function mountInKeepAlive(Child: typeof TaskManager | typeof SystemView) {
  const active = ref(true);
  const Host = defineComponent({
    setup() {
      return () => h(KeepAlive, null, { default: () => (active.value ? h(Child) : null) });
    },
  });
  const wrapper = mount(Host);
  return { wrapper, active };
}

describe("K66 — TaskManager.vue", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    tasksListRef.value = [];
    userProfileRef.value = { name: "LyraUser", language: "vi-VN" };
    sendMsgMock.mockReset();
    sendMsgMock.mockReturnValue(true);
    onTaskPlanReplyMock.mockClear();
    planReplyHandlers = [];
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("tạo task qua form (cả có mô tả và không mô tả), từ chối tiêu đề rỗng và đóng mở form", async () => {
    const wrapper = mount(TaskManager);
    expect(sendMsgMock).toHaveBeenCalledWith("get_tasks");
    expect(wrapper.find(".form-card").exists()).toBe(false);

    // Mở form rồi bấm Huỷ
    await wrapper.get(".hdr-top .btn-primary").trigger("click");
    expect(wrapper.find(".form-card").exists()).toBe(true);
    await wrapper.get(".f-actions .btn-ghost").trigger("click");
    expect(wrapper.find(".form-card").exists()).toBe(false);

    // Mở lại form, gõ khoảng trắng rồi nhấn Enter -> không gửi add_task
    await wrapper.get(".hdr-top .btn-primary").trigger("click");
    const titleInput = wrapper.get(".form-card input.input");
    await titleInput.setValue("   ");
    await titleInput.trigger("keyup.enter");
    expect(sendMsgMock).not.toHaveBeenCalledWith("add_task", expect.anything());
    expect((wrapper.get(".f-actions .btn-primary").element as HTMLButtonElement).disabled).toBe(
      true,
    );

    // Tạo task không mô tả với priority = high
    await titleInput.setValue("  Kiểm tra sao lưu DB  ");
    await wrapper.get(".form-card select.select").setValue("high");
    await wrapper.get(".f-actions .btn-primary").trigger("click");

    expect(sendMsgMock).toHaveBeenCalledWith("add_task", {
      title: "Kiểm tra sao lưu DB",
      description: "",
      priority: "high",
    });
    expect(wrapper.find(".form-card").exists()).toBe(false);
    expect(wrapper.find(".plan-panel").exists()).toBe(false);

    // Tạo task có mô tả -> sau 500ms tự mở khung lập kế hoạch nếu tasksList[0] đã xuất hiện
    await wrapper.get(".hdr-top .btn-primary").trigger("click");
    await wrapper.get(".form-card input.input").setValue("Lập lịch tuần mới");
    await wrapper.get(".form-card select.select").setValue("low");
    await wrapper.get(".form-card textarea.textarea").setValue("Chia 3 mục ưu tiên");
    await wrapper.get(".f-actions .btn-primary").trigger("click");

    expect(sendMsgMock).toHaveBeenCalledWith("add_task", {
      title: "Lập lịch tuần mới",
      description: "Chia 3 mục ưu tiên",
      priority: "low",
    });

    tasksListRef.value = [
      {
        id: "t-new",
        title: "Lập lịch tuần mới",
        description: "Chia 3 mục ưu tiên",
        status: "pending",
        priority: "low",
        createdAt: 1_700_000_000,
      },
    ];
    await nextTick();
    vi.advanceTimersByTime(500);
    await nextTick();

    expect(wrapper.find(".plan-panel").exists()).toBe(true);
    expect(wrapper.get(".plan-subtitle").text()).toBe("Lập lịch tuần mới");
    expect(wrapper.find(".typing-indicator").exists()).toBe(true);
    expect(wrapper.find(".msg-user .msg-bubble").text()).toBe("Chia 3 mục ưu tiên");

    wrapper.unmount();
  });

  it("chạy đủ 5 nút quickAdd và giữ an toàn khi tasksList là undefined", async () => {
    tasksListRef.value = undefined;
    const wrapper = mount(TaskManager);
    expect(wrapper.find(".empty-state").exists()).toBe(true);

    const quickBtns = wrapper.findAll(".q-btn");
    expect(quickBtns).toHaveLength(5);
    const expectedTitles = ["Check email", "News", "Weather", "Plan tomorrow", "AI News"];
    for (let i = 0; i < quickBtns.length; i++) {
      await quickBtns[i].trigger("click");
      expect(sendMsgMock).toHaveBeenCalledWith("add_task", {
        title: expectedTitles[i],
        priority: "medium",
      });
    }

    wrapper.unmount();
  });

  it("lọc đúng 4 trạng thái, chuẩn hoá các biến thể status/priority/createdAt và hiện trạng thái rỗng theo bộ lọc", async () => {
    tasksListRef.value = [
      {
        id: "t1",
        title: "Task chờ",
        status: "",
        priority: "high",
        createdAt: 1_700_000_000,
      },
      {
        id: "t2",
        title: "Task đang chạy gạch dưới",
        description: "Mô tả đang chạy",
        status: "in_progress",
        priority: "medium",
      },
      {
        id: "t3",
        title: "Task đang chạy dấu cách",
        status: "in progress",
        priority: "low",
      },
      {
        id: "t4",
        title: "Task hoàn tất",
        status: "completed",
        result: "Đã hoàn thành tốt",
      },
      {
        id: "t5",
        title: "Task kết thúc",
        status: "finished",
      },
    ];

    const wrapper = mount(TaskManager);
    const chips = wrapper.findAll(".stat-chip");
    expect(chips).toHaveLength(4);
    expect(chips[0].text()).toContain("5");
    expect(chips[1].text()).toContain("1");
    expect(chips[2].text()).toContain("2");
    expect(chips[3].text()).toContain("2");

    // Kiểm tra hiển thị description, result, priority badge, icon & createdAt
    expect(wrapper.text()).toContain("Mô tả đang chạy");
    expect(wrapper.text()).toContain("Đã hoàn thành tốt");
    expect(wrapper.findAll(".badge-danger")).toHaveLength(1);
    expect(wrapper.findAll(".badge-warning")).toHaveLength(1);
    expect(wrapper.findAll(".badge-info")).toHaveLength(3);
    expect(wrapper.findAll(".tc-icon").map((n) => n.text())).toEqual(["⏹️", "⏳", "⏳", "✅", "✅"]);
    expect(wrapper.findAll(".tc-date")[0].text().length).toBeGreaterThan(0);
    expect(wrapper.findAll(".tc-date")[1].text()).toBe("");

    // Lọc pending
    await chips[1].trigger("click");
    expect(wrapper.findAll(".task-card")).toHaveLength(1);
    expect(wrapper.get(".tc-title").text()).toBe("Task chờ");

    // Lọc in-progress
    await chips[2].trigger("click");
    expect(wrapper.findAll(".task-card")).toHaveLength(2);

    // Lọc done
    await chips[3].trigger("click");
    expect(wrapper.findAll(".task-card")).toHaveLength(2);

    // Chuyển toàn bộ về pending rồi kiểm nhánh rỗng cho bộ lọc done (`tm_empty_filter`)
    tasksListRef.value = [{ id: "only-pending", title: "Chỉ chờ", status: "pending" }];
    await nextTick();
    expect(wrapper.find(".empty-state").exists()).toBe(true);
    expect(wrapper.get(".empty-state p").text()).toContain("done");

    // Quay lại all
    await chips[0].trigger("click");
    expect(wrapper.findAll(".task-card")).toHaveLength(1);

    wrapper.unmount();
  });

  it("thực thi (executeTask), hoàn tất (completeTask), xoá (deleteTask) và chat lập kế hoạch nội bộ đầy đủ", async () => {
    tasksListRef.value = [
      { id: "t-p", title: "Việc cần chạy", status: "pending", priority: "high" },
      { id: "t-i", title: "Việc đang chạy", status: "in-progress", priority: "medium" },
      { id: "t-d", title: "Việc đã xong", status: "done", priority: "low" },
    ];

    const wrapper = mount(TaskManager);
    const cards = wrapper.findAll(".task-card");
    expect(cards).toHaveLength(3);

    // 1. Bấm thực thi (executeTask) trên task pending
    await cards[0].get(".btn-primary.btn-sm").trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("task_plan_chat", {
      taskId: "t-p",
      message: expect.any(String),
    });
    expect(sendMsgMock).toHaveBeenCalledWith("update_task", {
      id: "t-p",
      updates: { status: "in-progress" },
    });
    expect(wrapper.find(".plan-panel").exists()).toBe(true);

    // Đang planLoading=true -> gửi tin nhắn phải bị chặn sớm
    const planInput = wrapper.get(".plan-input");
    await planInput.setValue("Tin khi đang tải");
    await planInput.trigger("keyup.enter");
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "task_plan_chat")).toHaveLength(1);

    // 2. Nhận phản hồi AI (done=false) -> tắt planLoading, cuộn xuống đáy
    const chatBox = wrapper.get(".plan-chat").element as HTMLElement;
    Object.defineProperty(chatBox, "scrollHeight", { value: 420, configurable: true });
    planReplyHandlers.forEach((cb) =>
      cb({ taskId: "t-p", message: "Bạn muốn hoàn thành trước mấy giờ?", done: false }),
    );
    await nextTick();
    expect(wrapper.find(".typing-indicator").exists()).toBe(false);
    expect(wrapper.findAll(".msg-ai .msg-bubble")[0].text()).toContain("mấy giờ");
    expect(chatBox.scrollTop).toBe(420);

    // Gửi chuỗi rỗng -> chặn sớm
    await planInput.setValue("   ");
    await planInput.trigger("keyup.enter");
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "task_plan_chat")).toHaveLength(1);

    // Gửi trả lời thật của người dùng -> gọi task_plan_chat và xoá ô nhập
    await planInput.setValue("Trước 18h hôm nay");
    await wrapper.get(".plan-send").trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("task_plan_chat", {
      taskId: "t-p",
      message: "Trước 18h hôm nay",
    });
    expect((planInput.element as HTMLInputElement).value).toBe("");

    // 3. Nhận phản hồi AI kết thúc (done=true) -> sau 3000ms đóng khung và làm mới get_tasks
    const getTasksBefore = sendMsgMock.mock.calls.filter((c) => c[0] === "get_tasks").length;
    planReplyHandlers.forEach((cb) =>
      cb({ taskId: "t-p", message: "Kế hoạch đã chốt!", done: true }),
    );
    await nextTick();
    expect(wrapper.find(".plan-panel").exists()).toBe(true);
    vi.advanceTimersByTime(3000);
    await nextTick();
    expect(wrapper.find(".plan-panel").exists()).toBe(false);
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "get_tasks").length).toBe(
      getTasksBefore + 1,
    );

    // Nhận phản hồi AI cho taskId chưa có lịch sử chat -> tự khởi tạo mảng planChats[taskId]
    planReplyHandlers.forEach((cb) =>
      cb({ taskId: "t-orphan", message: "Tin lẻ", done: false }),
    );
    await nextTick();

    // 4. Bấm Hoàn tất (completeTask) trên task in-progress
    await cards[1].get(".btn-secondary.btn-sm").trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("update_task", {
      id: "t-i",
      updates: { status: "done" },
    });

    // 5. Mở khung lập kế hoạch bằng nút Plan (startPlanning), rồi bấm đóng (closePlanning)
    await cards[1].get(".btn-accent.btn-sm").trigger("click");
    expect(wrapper.find(".plan-panel").exists()).toBe(true);
    await wrapper.get(".plan-header .btn-ghost").trigger("click");
    expect(wrapper.find(".plan-panel").exists()).toBe(false);

    // 6. Xoá task ĐANG mở khung lập kế hoạch -> đóng khung rồi gọi delete_task
    await cards[1].get(".btn-accent.btn-sm").trigger("click");
    expect(wrapper.find(".plan-panel").exists()).toBe(true);
    await cards[1].get(".tc-actions .btn-ghost").trigger("click");
    expect(wrapper.find(".plan-panel").exists()).toBe(false);
    expect(sendMsgMock).toHaveBeenCalledWith("delete_task", { id: "t-i" });

    // 7. Xoá task KHÔNG mở khung lập kế hoạch -> gọi delete_task trực tiếp
    await cards[2].get(".tc-actions .btn-ghost").trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("delete_task", { id: "t-d" });

    wrapper.unmount();
  });

  it("vòng đời KeepAlive gọi lại get_tasks khi kích hoạt và tắt activePlanId khi ẩn tab", async () => {
    tasksListRef.value = [{ id: "t-ka", title: "Task KeepAlive", status: "pending" }];
    const { wrapper, active } = mountInKeepAlive(TaskManager);
    const initialCalls = sendMsgMock.mock.calls.filter((c) => c[0] === "get_tasks").length;
    expect(initialCalls).toBeGreaterThanOrEqual(1);

    // Mở khung lập kế hoạch
    await wrapper.get(".btn-accent.btn-sm").trigger("click");
    expect(wrapper.find(".plan-panel").exists()).toBe(true);

    // Ẩn tab -> onDeactivated xoá activePlanId
    active.value = false;
    await nextTick();

    // Hiện lại tab -> onActivated gọi thêm get_tasks và không còn mở plan-panel cũ
    active.value = true;
    await nextTick();
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "get_tasks").length).toBeGreaterThan(
      initialCalls,
    );
    expect(wrapper.find(".plan-panel").exists()).toBe(false);

    wrapper.unmount();
  });

  it("xử lý lỗi IPC khi sendMsg trả false: không sập giao diện và không mở nhầm plan-panel khi danh sách rỗng", async () => {
    sendMsgMock.mockReturnValue(false);
    tasksListRef.value = [];
    const wrapper = mount(TaskManager);

    // Tạo task có mô tả nhưng IPC trả false (tasksList vẫn rỗng)
    await wrapper.get(".hdr-top .btn-primary").trigger("click");
    await wrapper.get(".form-card input.input").setValue("Task lỗi IPC");
    await wrapper.get(".form-card textarea.textarea").setValue("Mô tả khi mất kết nối");
    await wrapper.get(".f-actions .btn-primary").trigger("click");

    expect(sendMsgMock).toHaveBeenCalledWith("add_task", {
      title: "Task lỗi IPC",
      description: "Mô tả khi mất kết nối",
      priority: "medium",
    });

    // Hết 500ms: tasksList vẫn rỗng -> nhánh `if (latest)` false, không throw và không mở panel
    vi.advanceTimersByTime(500);
    await nextTick();
    expect(wrapper.find(".plan-panel").exists()).toBe(false);
    expect(wrapper.find(".empty-state").exists()).toBe(true);

    // Đảm bảo update_task & delete_task khi IPC trả false cũng không crash component
    tasksListRef.value = [{ id: "t-err", title: "Task có sẵn", status: "in-progress" }];
    await nextTick();
    await wrapper.get(".btn-secondary.btn-sm").trigger("click");
    await wrapper.get(".tc-actions .btn-ghost").trigger("click");
    expect(sendMsgMock).toHaveBeenCalledWith("update_task", {
      id: "t-err",
      updates: { status: "done" },
    });
    expect(sendMsgMock).toHaveBeenCalledWith("delete_task", { id: "t-err" });

    wrapper.unmount();
  });
});

describe("K66 — SystemView.vue", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    isConnectedRef.value = true;
    systemStatusRef.value = null;
    preflightReportRef.value = null;
    userProfileRef.value = { name: "LyraUser", language: "vi-VN" };
    sendMsgMock.mockReset();
    sendMsgMock.mockReturnValue(true);
    hardwareProfileMock.mockReset();
    hardwareProfileMock.mockReturnValue({
      os: "Windows 11",
      cores: 14,
      ram: 32,
      gpu: "NVIDIA RTX 5060 Ti",
      isWeakGPU: false,
      webglVersion: "WebGL 2.0",
    });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("hiển thị trạng thái mất kết nối (isConnected=false) với 8 thẻ Offline và điểm Critical 0", async () => {
    isConnectedRef.value = false;
    systemStatusRef.value = null;
    preflightReportRef.value = null;

    const wrapper = mount(SystemView);
    expect(sendMsgMock).toHaveBeenCalledWith("get_preflight_status");
    expect(wrapper.get(".h-score").text()).toBe("0");
    expect(wrapper.get(".h-label").text()).toBe("Critical");
    expect(wrapper.findAll(".svc-card")).toHaveLength(8);
    expect(wrapper.findAll(".svc-card.offline")).toHaveLength(8);
    expect(wrapper.findAll(".svc-detail")[0].text()).toBe("Disconnected");
    expect(wrapper.findAll(".badge-danger")).toHaveLength(8);
    expect(wrapper.findAll(".svc-bottom .badge")[0].text()).toBe("Offline");
    expect(wrapper.get("[data-testid='preflight-report']").text()).toContain(
      "Đang kiểm tra môi trường chạy…",
    );
    expect(wrapper.find(".empty-logs").exists()).toBe(true);

    wrapper.unmount();
  });

  it("hiển thị trạng thái đang tải khi đã kết nối nhưng thiếu healthChecks và thiếu mọi trường số liệu", async () => {
    isConnectedRef.value = true;
    systemStatusRef.value = {};
    preflightReportRef.value = { items: [] };
    hardwareProfileMock.mockReturnValue({
      os: "Windows 11",
      cores: 8,
      ram: 16,
      gpu: "Intel UHD Graphics",
      isWeakGPU: true,
      webglVersion: "WebGL 1.0",
    });

    const wrapper = mount(SystemView);
    await nextTick();
    expect(wrapper.findAll(".svc-card.loading")).toHaveLength(8);
    expect(wrapper.findAll(".svc-bottom .badge")[0].text()).toBe("Checking");
    expect(wrapper.findAll(".svc-bottom .badge-info")).toHaveLength(8);

    // Các trường bị thiếu rơi về fallback '--' và '...'
    const metaVals = wrapper.findAll(".hm-v").map((n) => n.text());
    expect(metaVals).toEqual(["--", "--", "--", "--", "--"]);
    expect(wrapper.text()).toContain("...");
    expect(wrapper.text()).toContain("16 GB");
    expect(wrapper.text()).toContain("ONBOARD");
    expect(wrapper.get("[data-testid='preflight-report']").text()).toContain(
      "Không nhận được dữ liệu preflight.",
    );

    wrapper.unmount();
  });

  it("hiển thị đầy đủ 100% Healthy (online + busy), uptime giờ/phút, preflight 3 trạng thái và telemetry logs", async () => {
    isConnectedRef.value = true;
    systemStatusRef.value = {
      engineMode: "native",
      uptime: 7325, // 2h 2m
      memoryUsage: 104_857_600, // 100 MB
      rssMemory: 209_715_200, // 200 MB
      model: "gemma-4-E4B-it-qat",
      osStats: {
        networkStatus: "LAN 1Gbps",
        diskInfo: "E: 80 GB free",
        cpuModel: "Intel Core i5-14600KF",
        totalRamGB: 48,
      },
      healthChecks: {
        gateway: { status: "online", detail: "In-process ready" },
        aiEngine: { status: "busy", latencyMs: 18, detail: "Generating reply" },
        orchestrator: { status: "online", detail: "DAG idle" },
        voiceEngine: { status: "online", latencyMs: 7, detail: "Duplex ready" },
        memory: { status: "online", detail: "SQLite WAL ok" },
        vramGuard: { isYielded: false, detail: "14.5 GB free" },
        whisper: { status: "unknown", detail: "Probe unavailable" },
        remoteControl: {
          enabled: true,
          telegram: { status: "online" },
          zalo: { status: "offline" },
        },
      },
      telemetry: [
        { level: "info", time: 1_700_000_000_000, message: "Core booted" },
        { level: "warning", time: 1_700_000_005_000, message: "VRAM spike" },
        { level: "error", time: 1_700_000_010_000, message: "Probe timeout" },
      ],
    };
    preflightReportRef.value = {
      items: [
        { name: "Router LLM", available: true, status: "gemma-4-E4B ready" },
        {
          name: "Embedding",
          available: false,
          status: "Missing model.onnx",
          consequence: "Tắt bộ nhớ dài hạn",
        },
        { name: "Telegram", available: null, status: "Not configured" },
      ],
    };

    const wrapper = mount(SystemView);
    await nextTick();
    expect(wrapper.get(".h-score").text()).toBe("100");
    // Healthy dùng bản dịch `t('sys_healthy')`
    expect(wrapper.get(".h-label").text().length).toBeGreaterThan(0);
    expect(wrapper.get(".h-label").text()).not.toBe("Degraded");
    expect(wrapper.get(".h-label").text()).not.toBe("Critical");

    const metaVals = wrapper.findAll(".hm-v").map((n) => n.text());
    expect(metaVals).toEqual([
      "2h 2m",
      "Native (in-process)",
      "100 MB",
      "200 MB",
      "gemma-4-E4B-it-qat",
    ]);

    // Badge văn bản cho online, busy, unknown
    const badges = wrapper.findAll(".svc-bottom .badge").map((n) => n.text());
    expect(badges).toContain("Online");
    expect(badges).toContain("Busy");
    expect(badges).toContain("Unknown");
    expect(wrapper.findAll(".svc-lat").map((n) => n.text())).toEqual(["18ms", "7ms"]);
    expect(wrapper.text()).toContain("TG: online · Zalo: offline");

    // Hardware & OS stats
    expect(wrapper.text()).toContain("LAN 1Gbps");
    expect(wrapper.text()).toContain("E: 80 GB free");
    expect(wrapper.text()).toContain("Intel Core i5-14600KF");
    expect(wrapper.text()).toContain("48 GB");
    expect(wrapper.text()).toContain("DISCRETE");

    // Preflight 3 trạng thái: ok / missing + consequence / unknown
    const pfRows = wrapper.findAll(".preflight-row");
    expect(pfRows).toHaveLength(3);
    expect(pfRows[0].text()).toContain("Sẵn sàng");
    expect(pfRows[1].text()).toContain("Mất năng lực");
    expect(pfRows[1].text()).toContain("Tắt bộ nhớ dài hạn");
    expect(pfRows[2].text()).toContain("Chưa cấu hình");

    // Telemetry 3 dòng log
    const logs = wrapper.findAll(".log-item");
    expect(logs).toHaveLength(3);
    expect(logs[0].text()).toContain("Core booted");
    expect(logs[1].text()).toContain("VRAM spike");
    expect(logs[2].text()).toContain("Probe timeout");

    wrapper.unmount();
  });

  it("hiển thị trạng thái Degraded (50%), uptime dưới 1 giờ, vramGuard isYielded, remoteControl standby/not_configured", async () => {
    isConnectedRef.value = true;
    systemStatusRef.value = {
      engineMode: "legacy",
      uptime: 125, // 2m 5s
      healthChecks: {
        gateway: { status: "online" },
        aiEngine: { status: "online" },
        orchestrator: { status: "degraded", detail: "High queue" },
        memory: { status: "offline", detail: "DB locked" },
        vramGuard: { isYielded: true, detail: "Yielded to game" },
        whisper: { status: "not_configured" },
        remoteControl: {
          enabled: true,
          telegram: { status: "offline" },
          zalo: { status: "online" },
        },
      },
    };

    const wrapper = mount(SystemView);
    expect(wrapper.get(".h-score").text()).toBe("50");
    expect(wrapper.get(".h-label").text()).toBe("Degraded");
    expect(wrapper.findAll(".hm-v")[0].text()).toBe("2m 5s");
    expect(wrapper.findAll(".hm-v")[1].text()).toBe("--");

    const badges = wrapper.findAll(".svc-bottom .badge").map((n) => n.text());
    expect(badges).toContain("Degraded");
    expect(badges).toContain("Standby");
    expect(badges).toContain("N/A");
    expect(badges).toContain("Offline");

    // Chuyển remoteControl.enabled = false -> not_configured + sys_not_enabled
    systemStatusRef.value = {
      ...(systemStatusRef.value || {}),
      healthChecks: {
        ...((systemStatusRef.value?.healthChecks as Record<string, unknown>) || {}),
        remoteControl: { enabled: false },
      },
    };
    await nextTick();
    expect(wrapper.findAll(".svc-bottom .badge")[7].text()).toBe("N/A");

    wrapper.unmount();
  });

  it("KeepAlive polling khởi động/dừng sạch theo onActivated, onDeactivated và onUnmounted", async () => {
    const { wrapper, active } = mountInKeepAlive(SystemView);
    // onMounted gọi get_preflight_status; onActivated gọi startPoll -> 1 lần get_system_status ngay lập tức
    expect(sendMsgMock).toHaveBeenCalledWith("get_preflight_status");
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "get_system_status")).toHaveLength(1);

    // Sau 6000ms (2 chu kỳ 3000ms) -> tổng 3 lần get_system_status
    vi.advanceTimersByTime(6000);
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "get_system_status")).toHaveLength(3);

    // Ẩn tab -> onDeactivated gọi stopPoll -> thêm 9000ms không gọi thêm lần nào
    active.value = false;
    await nextTick();
    vi.advanceTimersByTime(9000);
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "get_system_status")).toHaveLength(3);

    // Hiện lại tab -> onActivated gọi startPoll lại (+1 ngay, +1 sau 3000ms)
    active.value = true;
    await nextTick();
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "get_system_status")).toHaveLength(4);
    vi.advanceTimersByTime(3000);
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "get_system_status")).toHaveLength(5);

    // Unmount -> onUnmounted gọi stopPoll, không rò interval
    wrapper.unmount();
    vi.advanceTimersByTime(9000);
    expect(sendMsgMock.mock.calls.filter((c) => c[0] === "get_system_status")).toHaveLength(5);
  });
});
