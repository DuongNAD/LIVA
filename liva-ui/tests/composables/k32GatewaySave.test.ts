import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const tauriInvokeSpy = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => tauriInvokeSpy(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

describe("K32 BL-15: useGateway updateConfig & saveUserProfile await core IPC", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.resetModules();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    vi.restoreAllMocks();
  });

  it("rejects with Vietnamese error outside Tauri and does not falsely mutate userProfile", async () => {
    const { useGateway } = await import("../../src/composables/useGateway");
    const gw = useGateway();

    await expect(gw.updateConfig({ system: { geolocationEnabled: true } })).rejects.toThrow(
      /Chưa kết nối tới lõi LIVA/i,
    );
    await expect(gw.saveUserProfile({ name: "An", language: "vi-VN" })).rejects.toThrow(
      /Chưa kết nối tới lõi LIVA/i,
    );
    expect(gw.userProfile.value).toBeNull();
  });

  it("rejects when native_ipc_call fails and only commits userProfile after core confirms", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const { useGateway } = await import("../../src/composables/useGateway");
    const gw = useGateway();

    tauriInvokeSpy.mockRejectedValueOnce(new Error("permission denied"));
    await expect(gw.updateConfig({ system: { geolocationEnabled: true } })).rejects.toThrow(
      /permission denied/i,
    );

    tauriInvokeSpy.mockRejectedValueOnce(new Error("disk full"));
    await expect(gw.saveUserProfile({ name: "An", language: "vi-VN" })).rejects.toThrow(
      /disk full/i,
    );
    expect(gw.userProfile.value).toBeNull();

    tauriInvokeSpy.mockResolvedValueOnce({ ok: true });
    await expect(gw.saveUserProfile({ name: "An", language: "vi-VN" })).resolves.toBeUndefined();
    expect(gw.userProfile.value).toEqual({ name: "An", language: "vi-VN" });
  });
});
