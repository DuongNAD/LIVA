import { ref } from "vue";
import { mount } from "@vue/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { IPlatformAdapter } from "../../src/platform/IPlatformAdapter";

const invokeMock = vi.fn();
const listenMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  Channel: class FakeChannel<T> {
    onmessage: ((event: T) => void) | null = null;
  },
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

import {
  buildChatCompletionPayload,
  errorEventFor,
  responseEventFor,
  useWidgetTransport,
  WIDGET_STREAM_SAFETY_TIMEOUT_MS,
  type IpcStreamChunk,
  type VoiceIpcEvent,
} from "../../src/composables/useWidgetTransport";
import type { GatewayMessage } from "../../src/types/gateway";

function setupTransport(overrides: {
  platform?: IPlatformAdapter | undefined;
  allowWsReconnect?: boolean;
  withViseme?: boolean;
} = {}) {
  const engineStatus = ref("idle");
  const onConnected = vi.fn();
  const onDisconnected = vi.fn();
  const onJsonMessage = vi.fn<(m: GatewayMessage) => void>();
  const onSpeakerBinary = vi.fn();
  const onFlushBinary = vi.fn();
  const onVisemeBinary = overrides.withViseme === false ? undefined : vi.fn();

  let api!: ReturnType<typeof useWidgetTransport>;
  const wrapper = mount({
    setup() {
      api = useWidgetTransport({
        platform: overrides.platform,
        engineStatus,
        allowWsReconnect: overrides.allowWsReconnect,
        onConnected,
        onDisconnected,
        onJsonMessage,
        onSpeakerBinary,
        onFlushBinary,
        onVisemeBinary,
      });
      return () => null;
    },
  });

  return {
    wrapper,
    api,
    engineStatus,
    onConnected,
    onDisconnected,
    onJsonMessage,
    onSpeakerBinary,
    onFlushBinary,
    onVisemeBinary,
  };
}

describe("useWidgetTransport.ts — D30 branch coverage (Tauri stream, errors, voice IPC, draft guards)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("helper responseEventFor / errorEventFor / buildChatCompletionPayload ánh xạ đúng tên sự kiện và payload", () => {
    expect(responseEventFor("get_config")).toBe("config_data");
    expect(responseEventFor("get_user_profile")).toBe("user_profile");
    expect(responseEventFor("custom_cmd")).toBe("custom_cmd_response");
    expect(errorEventFor("custom_cmd")).toBe("custom_cmd_error");
    expect(buildChatCompletionPayload("Xin chào")).toEqual({
      messages: [{ role: "user", content: "Xin chào" }],
      stream: true,
    });
  });

  it("streamChatTurn xử lý mảnh thought/token/rỗng, fallback streamedText, bỏ qua mảnh trễ và xử lý lỗi", async () => {
    let streamCallback: ((ev: { payload: IpcStreamChunk }) => void) | null = null;
    const unlistenSpy = vi.fn();
    listenMock.mockImplementation(async (_channel: string, cb: (ev: { payload: IpcStreamChunk }) => void) => {
      streamCallback = cb;
      return unlistenSpy;
    });

    let resolveInvoke!: (val: unknown) => void;
    const invokeBackend = vi.fn(
      () =>
        new Promise((resolve) => {
          resolveInvoke = resolve;
        }),
    );

    const ctx = setupTransport({
      platform: { platformName: "tauri", invokeBackend } as unknown as IPlatformAdapter,
    });

    ctx.api.sendMsg("user_voice_command", { text: "Chào Lyra" });
    await Promise.resolve();
    await Promise.resolve();

    expect(ctx.onJsonMessage).toHaveBeenCalledWith({ event: "ai_thinking_start", payload: {} });

    // Mảnh rỗng (done) bị bỏ qua -> chưa phát ai_stream_start
    streamCallback?.({ payload: { data: { done: true } } });
    expect(ctx.onJsonMessage.mock.calls.some((c) => c[0].event === "ai_stream_start")).toBe(false);

    // Mảnh suy nghĩ (isThought: true) kích ai_stream_start nhưng KHÔNG cộng vào streamedText
    streamCallback?.({ payload: { data: { textChunk: "nghĩ...", isThought: true } } });
    // Mảnh chữ thường qua trường `token` cộng vào streamedText
    streamCallback?.({ payload: { data: { token: "Xin chào!" } } });

    // Invoke trả về không có trường `text` -> rơi về `streamedText` ("Xin chào!")
    resolveInvoke({});
    await Promise.resolve();
    await Promise.resolve();

    // Mảnh trễ sau khi settled bị bỏ qua — không được phát thêm ai_stream_chunk
    streamCallback?.({ payload: { data: { token: "trễ" } } });

    expect(unlistenSpy).toHaveBeenCalledTimes(1);
    expect(ctx.onJsonMessage).not.toHaveBeenCalledWith({
      event: "ai_stream_chunk",
      payload: { textChunk: "trễ", isThought: false },
    });
    expect(ctx.onJsonMessage).toHaveBeenCalledWith({
      event: "ai_spoken_response",
      payload: { text: "Xin chào!" },
    });
    expect(ctx.onJsonMessage).toHaveBeenCalledWith({ event: "ai_thinking_end", payload: {} });

    // Nhánh lỗi: listen() ném lỗi nhưng invoke vẫn chạy và từ chối bằng chuỗi thường -> phát ⚠️ <err>
    listenMock.mockRejectedValueOnce(new Error("listen failed"));
    invokeBackend.mockRejectedValueOnce("Backend timeout");
    ctx.onJsonMessage.mockClear();
    ctx.api.sendMsg("user_voice_command", { text: "Thử lỗi" });
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();

    expect(ctx.onJsonMessage).toHaveBeenCalledWith({
      event: "ai_spoken_response",
      payload: { text: "⚠️ Backend timeout" },
    });
    expect(ctx.onJsonMessage).toHaveBeenCalledWith({ event: "ai_thinking_end", payload: {} });

    ctx.wrapper.unmount();
  });

  it("streamChatTurn tự gỡ listener sau WIDGET_STREAM_SAFETY_TIMEOUT_MS và dừng sạch khi transport đóng lúc đang chờ listen", async () => {
    const unlisten1 = vi.fn();
    listenMock.mockResolvedValueOnce(unlisten1);
    const invokeBackend = vi.fn(() => new Promise(() => {})); // cố tình treo

    const ctx = setupTransport({
      platform: { platformName: "tauri", invokeBackend } as unknown as IPlatformAdapter,
    });

    ctx.api.sendMsg("user_voice_command", { text: "Treo" });
    await Promise.resolve();
    await Promise.resolve();

    vi.advanceTimersByTime(WIDGET_STREAM_SAFETY_TIMEOUT_MS);
    expect(unlisten1).toHaveBeenCalledTimes(1);

    // Đóng transport trong lúc listen đang chờ -> bỏ lượt mà không gọi native_ipc_call_stream thêm
    let resolveListen!: (fn: () => void) => void;
    const unlisten2 = vi.fn();
    listenMock.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveListen = resolve;
        }),
    );
    invokeBackend.mockClear();

    ctx.api.sendMsg("user_voice_command", { text: "Hủy giữa chừng" });
    ctx.api.closeTransport();
    resolveListen(unlisten2);
    await Promise.resolve();
    await Promise.resolve();

    expect(unlisten2).toHaveBeenCalledTimes(1);
    expect(invokeBackend).not.toHaveBeenCalled();

    ctx.wrapper.unmount();
  });

  it("sendMsg Tauri xử lý interrupt (cả invokeBackend lẫn invoke trực tiếp), lỗi lệnh, confirmDraft/cancelDraft guards", async () => {
    const invokeBackend = vi.fn().mockRejectedValueOnce(new Error("interrupt fail"));
    const ctx1 = setupTransport({
      platform: { platformName: "tauri", invokeBackend } as unknown as IPlatformAdapter,
    });

    ctx1.api.interrupt(7);
    await Promise.resolve();
    expect(invokeBackend).toHaveBeenCalledWith("voice_interrupt", { epoch_id: 7 });

    // Không có pendingDraft -> confirmDraft / cancelDraft bỏ qua
    invokeBackend.mockClear();
    ctx1.api.confirmDraft();
    ctx1.api.cancelDraft();
    expect(invokeBackend).not.toHaveBeenCalled();

    // Có pendingDraft -> confirmDraft đặt draftBusy=true, gọi lần 2 bị chặn
    invokeBackend.mockResolvedValueOnce({ ok: true });
    ctx1.api.pendingDraft.value = { draft_id: "dr-1" } as unknown as NonNullable<typeof ctx1.api.pendingDraft.value>;
    ctx1.api.confirmDraft();
    expect(ctx1.api.draftBusy.value).toBe(true);
    ctx1.api.confirmDraft(); // bị chặn bởi draftBusy
    expect(invokeBackend).toHaveBeenCalledTimes(1);
    expect(invokeBackend).toHaveBeenCalledWith("native_ipc_call", {
      command: "message:confirm",
      payload: { draftId: "dr-1" },
    });

    // Reset draftBusy và test cancelDraft + lỗi lệnh IPC
    ctx1.api.draftBusy.value = false;
    invokeBackend.mockRejectedValueOnce(new Error("Draft expired"));
    ctx1.api.cancelDraft();
    await Promise.resolve();
    await Promise.resolve();
    expect(ctx1.onJsonMessage).toHaveBeenCalledWith({
      event: "message:cancel_error",
      payload: { command: "message:cancel", error: "Draft expired" },
    });

    // Fallback gọi `invoke` trực tiếp khi platform không định nghĩa invokeBackend
    invokeMock.mockRejectedValueOnce(new Error("direct interrupt fail"));
    const ctx2 = setupTransport({
      platform: { platformName: "tauri" } as unknown as IPlatformAdapter,
    });
    ctx2.api.interrupt();
    await Promise.resolve();
    expect(invokeMock).toHaveBeenCalledWith("voice_interrupt", { epoch_id: 0 });

    ctx1.wrapper.unmount();
    ctx2.wrapper.unmount();
  });

  it("connectWebSocket Tauri xử lý đủ VoiceIpcEvent (Speaker, Viseme, Flush, TextEvent), transportWrapper.send và nhánh lỗi subscribe", async () => {
    let capturedChannel: { onmessage: ((event: VoiceIpcEvent) => void) | null } | null = null;
    const invokeBackend = vi.fn(async (cmd: string, args: Record<string, unknown>) => {
      if (cmd === "voice_subscribe") {
        capturedChannel = args.channel as { onmessage: ((event: VoiceIpcEvent) => void) | null };
      }
      return { ok: true };
    });

    const ctx = setupTransport({
      platform: { platformName: "tauri", invokeBackend } as unknown as IPlatformAdapter,
    });

    await ctx.api.connectWebSocket();
    expect(ctx.engineStatus.value).toBe("ready");
    expect(ctx.onConnected).toHaveBeenCalledTimes(1);
    expect(capturedChannel).not.toBeNull();

    // Speaker event -> đóng gói header 8 byte + Float32 samples
    capturedChannel?.onmessage?.({
      type: "Speaker",
      data: { turn_epoch: 3, sample_rate: 16000, samples: [0.5, -0.5] },
    });
    expect(ctx.onSpeakerBinary).toHaveBeenCalledTimes(1);
    expect(ctx.onSpeakerBinary.mock.calls[0][1]).toBe(3);

    // Viseme event -> mã hoá JSON sang Uint8Array
    capturedChannel?.onmessage?.({
      type: "viseme",
      data: { turn_epoch: 3, base_seq_id: 2, visemes: [{ v: "aa", t_ms: 0 }] },
    });
    expect(ctx.onVisemeBinary).toHaveBeenCalledTimes(1);

    // Flush event (có và không có seq_id)
    capturedChannel?.onmessage?.({ type: "Flush", data: { seq_id: 9 } });
    capturedChannel?.onmessage?.({ type: "flush", data: {} });
    expect(ctx.onFlushBinary).toHaveBeenNthCalledWith(1, 9);
    expect(ctx.onFlushBinary).toHaveBeenNthCalledWith(2, 0);

    // TextEvent -> chuyển tiếp vào onJsonMessage
    capturedChannel?.onmessage?.({
      type: "text_event",
      data: { event: "voice_state", payload: { state: "listening" } },
    });
    expect(ctx.onJsonMessage).toHaveBeenCalledWith({
      event: "voice_state",
      payload: { state: "listening" },
    });

    // transportWrapper.send hợp lệ và JSON hỏng (không throw)
    const wrapperObj = ctx.api.ws.value as { send: (d: string) => void; close: () => void };
    wrapperObj.send(JSON.stringify({ command: "get_config" }));
    wrapperObj.send("{invalid-json");
    await Promise.resolve();
    expect(invokeBackend).toHaveBeenCalledWith("native_ipc_call", {
      command: "get_config",
      payload: {},
    });

    // Đóng qua wrapper.close()
    wrapperObj.close();
    expect(ctx.engineStatus.value).toBe("closed");
    expect(ctx.onDisconnected).toHaveBeenCalled();

    // Khi voice_subscribe thất bại và không có WebSocket -> chuyển engineStatus = 'error'
    vi.stubGlobal("WebSocket", undefined);
    const failInvoke = vi.fn().mockRejectedValue(new Error("subscribe denied"));
    const ctxFail = setupTransport({
      platform: { platformName: "tauri", invokeBackend: failInvoke } as unknown as IPlatformAdapter,
    });
    await ctxFail.api.connectWebSocket();
    expect(ctxFail.engineStatus.value).toBe("error");

    ctx.wrapper.unmount();
    ctxFail.wrapper.unmount();
  });
});
