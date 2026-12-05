import { flushPromises } from "@vue/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
const listenMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

describe("useGateway.ts — D30 branch coverage (Tauri IPC mapTauriResponse, stream, errors, callbacks)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    vi.resetModules();
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
      invoke: invokeMock,
    };
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("mapTauriResponse ánh xạ đầy đủ các lệnh Tauri IPC và bảo vệ store khỏi payload rỗng/partial", async () => {
    const responses: Record<string, unknown> = {
      get_config: { general: { theme: "dark" } },
      update_config: { success: true },
      get_ai_config: { ai: { provider: "local", model: "gemma-4" } },
      get_voice_status: { voice: { enabled: true } },
      get_voice_profiles: { profiles: ["vi-piper", { id: "custom", name: "Custom", language: "en-US", isActive: true }] },
      "voice:list_vieneu_voices": {
        voices: [{ id: "truc-ly", name: "Trúc Ly" }],
        current: "truc-ly",
        enabled: true,
        applied: "Đã chọn Trúc Ly",
      },
      "voice:set_vieneu_voice": {
        current: "truc-ly",
        enabled: true,
      },
      "consent:get": { scopes: { vision: true }, entries: [] },
      get_system_status: { osStats: { cpuUsage: 12 } },
      get_preflight_status: { ready: true, items: [{ name: "llm", status: "ok", available: true }] },
      get_skills_list: { skills: [{ id: "s1", name: "Notes" }] },
      get_user_profile: { name: "Dương", language: "vi-VN" },
      update_user_profile: { success: true },
      get_tasks: { tasks: [{ id: "t1", title: "Task 1" }] },
      get_avatar_models: { models3d: [{ filename: "Lyra.vrm" }], models2d: [{ filename: "pio" }] },
      get_memory_data: {
        l0: [],
        l0_5: "",
        facts: [{ key: "city", value: "HN" }, { key: "pet", value: "Cat" }],
        events: [],
        vectors: [],
      },
      delete_memory_fact: { success: true },
      consolidate_memory: { ok: true },
      task_plan_chat: { taskId: "t1", message: "Plan OK", done: true },
      reset_memory: { cleared: true },
      "memory:delete_subject": { deleted: 2 },
      memory_updated: {},
      "vision:ask": { text: "Có một chiếc cốc màu đỏ" },
      ai_expert_suggestion: { goi_y_expert: true, do_kho: "cao", user_text: "Tối ưu SQL" },
    };

    invokeMock.mockImplementation(async (_cmd: string, args: { command: string }) => {
      return responses[args.command];
    });

    const mod = await import("../../src/composables/useGateway");
    const gw = mod.useGateway();

    // Kiểm helper gatewayPrincipalForPath & bootstrapCommandsForPrincipal
    expect(mod.gatewayPrincipalForPath("/")).toBe("widget");
    expect(mod.gatewayPrincipalForPath("/widget.html")).toBe("widget");
    expect(mod.gatewayPrincipalForPath("/dashboard.html")).toBe("dashboard");
    expect(mod.gatewayPrincipalForPath("/cup.html")).toBe("remote");
    expect(mod.bootstrapCommandsForPrincipal("widget")).toContain("get_config");
    expect(mod.bootstrapCommandsForPrincipal("dashboard")).toContain("get_memory_data");
    expect(mod.bootstrapCommandsForPrincipal("remote")).toEqual([]);

    const taskReplies: unknown[] = [];
    const memResets: unknown[] = [];
    const memUpdates = vi.fn();
    const expertSuggestions: unknown[] = [];
    // Đăng ký thêm callback cố tình throw để xác nhận bộ phát cô lập lỗi giữa các listener
    gw.onTaskPlanReply(() => { throw new Error("boom"); });
    gw.onTaskPlanReply((p) => taskReplies.push(p));
    gw.onMemoryResetResult((p) => memResets.push(p));
    gw.onMemoryUpdated(memUpdates);
    gw.onExpertSuggestion((p) => expertSuggestions.push(p));

    const commands: Array<[string, Record<string, unknown>?]> = [
      ["get_config"],
      ["update_config", { voice: { enabled: true } }],
      ["get_ai_config"],
      ["get_voice_status"],
      ["get_voice_profiles"],
      ["voice:list_vieneu_voices"],
      ["voice:set_vieneu_voice", { voice: "truc-ly" }],
      ["consent:get"],
      ["get_system_status"],
      ["get_preflight_status"],
      ["get_skills_list"],
      ["get_user_profile"],
      ["update_user_profile", { language: "en-US" }],
      ["get_tasks"],
      ["get_avatar_models"],
      ["get_memory_data"],
      ["delete_memory_fact", { key: "city" }],
      ["consolidate_memory"],
      ["task_plan_chat", { taskId: "t1", message: "hi" }],
      ["reset_memory"],
      ["memory:delete_subject", { subject: "demo" }],
      ["memory_updated"],
      ["vision:ask", { question: "what?" }],
      ["ai_expert_suggestion"],
    ];

    for (const [cmd, payload] of commands) {
      expect(gw.sendMsg(cmd, payload ?? {})).toBe(true);
      await flushPromises();
    }

    // Xác minh kết quả state thực sự sau ánh xạ
    expect(gw.configData.value).toMatchObject({ general: { theme: "dark" }, voice: { enabled: true } });
    expect(gw.aiConfig.value).toMatchObject({ provider: "local", model: "gemma-4" });
    expect(gw.voiceStatus.value).toMatchObject({ enabled: true });
    expect(gw.voiceProfiles.value).toHaveLength(2);
    expect(gw.voiceProfiles.value[0]).toMatchObject({ id: "vi-piper", name: "vi-piper", language: "vi-VN" });
    // voice:set_vieneu_voice không xoá danh sách giọng hiện có
    expect(gw.vieneuVoices.value).toHaveLength(1);
    expect(gw.vieneuCurrent.value).toBe("truc-ly");
    expect(gw.vieneuEnabled.value).toBe(true);
    expect(gw.vieneuNotice.value).toBe("Đã chọn Trúc Ly");
    expect(gw.userProfile.value).toMatchObject({ name: "Dương", language: "en-US" });
    expect(gw.skillsList.value).toHaveLength(1);
    expect(gw.tasksList.value).toHaveLength(1);
    expect(gw.avatarModels3D.value).toHaveLength(1);
    expect(gw.avatarModels2D.value).toHaveLength(1);
    expect(gw.memoryData.value.facts.map((f) => f.key)).toEqual(["pet"]);
    expect(memUpdates).toHaveBeenCalledTimes(2);
    expect(taskReplies).toEqual([{ taskId: "t1", message: "Plan OK", done: true }]);
    expect(memResets).toEqual([{ cleared: true }, { deleted: 2 }]);
    expect(expertSuggestions).toHaveLength(1);

    // update_config trả object cấu hình đầy đủ + update_user_profile trả hồ sơ đầy đủ
    responses.update_config = { ai: { model: "gemma-full" } };
    responses.update_user_profile = { name: "Updated", language: "vi-VN" };
    gw.sendMsg("update_config", {});
    await flushPromises();
    gw.sendMsg("update_user_profile", {});
    await flushPromises();
    expect(gw.configData.value).toEqual({ ai: { model: "gemma-full" } });
    expect(gw.userProfile.value).toEqual({ name: "Updated", language: "vi-VN" });

    gw.destroy();
  });

  it("handleTauriStream xử lý chunk token, fallback event payload, done cleanup, safety timeout và lỗi stream", async () => {
    let streamCb: ((ev: { payload: unknown }) => void) | null = null;
    const unlistenSpy = vi.fn();
    listenMock.mockImplementation(async (_ch: string, cb: (ev: { payload: unknown }) => void) => {
      streamCb = cb;
      return unlistenSpy;
    });
    invokeMock.mockResolvedValue({ ok: true });

    const mod = await import("../../src/composables/useGateway");
    const gw = mod.useGateway();

    const replies: unknown[] = [];
    gw.onTaskPlanReply((p) => replies.push(p));

    expect(gw.sendMsg("task_plan_chat", { taskId: "t-stream", stream: true })).toBe(true);
    await flushPromises();

    // Payload null bỏ qua; chunk có data.token phát reply; chunk có payload fallback phát reply; chunk done=true gỡ listener
    streamCb?.({ payload: null });
    streamCb?.({ payload: { data: { token: "Bước 1", taskId: "t-stream", done: false } } });
    streamCb?.({ payload: { event: "task_plan_reply", payload: { taskId: "t-stream", message: "Bước 2", done: false } } });
    streamCb?.({ payload: { data: { token: "", task_id: "t-stream", done: true } } });

    expect(replies).toEqual([
      { taskId: "t-stream", message: "Bước 1", done: false },
      { taskId: "t-stream", message: "Bước 2", done: false },
      { taskId: "t-stream", message: "", done: true },
    ]);
    expect(unlistenSpy).toHaveBeenCalledTimes(1);

    // Nhánh timeout an toàn 5 phút khi không có mảnh done
    const unlistenTimeout = vi.fn();
    listenMock.mockResolvedValueOnce(unlistenTimeout);
    invokeMock.mockImplementationOnce(() => new Promise(() => {}));
    gw.sendMsg("task_plan_chat", { taskId: "t-hang", stream: true });
    await flushPromises();
    vi.advanceTimersByTime(300_000);
    expect(unlistenTimeout).toHaveBeenCalledTimes(1);

    // Nhánh lỗi invoke trong stream -> dọn sạch timer + unlisten
    const unlistenErr = vi.fn();
    listenMock.mockResolvedValueOnce(unlistenErr);
    invokeMock.mockRejectedValueOnce(new Error("stream crashed"));
    gw.sendMsg("task_plan_chat", { taskId: "t-err", stream: true });
    await flushPromises();
    expect(unlistenErr).toHaveBeenCalledTimes(1);

    gw.destroy();
  });
});
