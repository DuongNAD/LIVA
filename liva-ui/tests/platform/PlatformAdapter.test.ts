import { vi, describe, it, expect, beforeEach, afterEach } from "vitest";
import { MockWebAdapter } from "../../src/platform/MockWebAdapter";
import { TauriAdapter } from "../../src/platform/TauriAdapter";
import { detectPlatform } from "../../src/platform/index";

const mockInvoke = vi.fn();
const mockHide = vi.fn();
const mockExit = vi.fn();
const mockListen = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: any[]) => mockInvoke(...args),
}));

vi.mock("@tauri-apps/api/window", () => ({
  Window: {
    getCurrent: () => ({
      hide: () => mockHide(),
    }),
  },
}));

vi.mock("@tauri-apps/plugin-process", () => ({
  exit: (...args: any[]) => mockExit(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: any[]) => mockListen(...args),
}));

describe("Platform Adapters", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  describe("MockWebAdapter", () => {
    it("should initialize and add class to document body", () => {
      const adapter = new MockWebAdapter();
      expect(adapter.platformName).toBe("web");
      expect(document.body.classList.contains("web-mock-mode")).toBe(true);
    });

    it("should return window size", async () => {
      const adapter = new MockWebAdapter();
      const size = await adapter.getWindowSize();
      expect(size).toHaveProperty("width");
      expect(size).toHaveProperty("height");
    });

    it("should mock toggleGhostMode, minimizeToTray, invokeBackend without errors", async () => {
      const adapter = new MockWebAdapter();
      await expect(adapter.toggleGhostMode(true)).resolves.not.toThrow();
      await expect(adapter.minimizeToTray()).resolves.not.toThrow();
      const res = await adapter.invokeBackend("some_command", { arg: 1 });
      expect(res).toBeNull();
    });

    it("should mock quitApp by calling window.close", async () => {
      const adapter = new MockWebAdapter();
      const closeSpy = vi.spyOn(window, "close").mockImplementation(() => {});
      await adapter.quitApp();
      expect(closeSpy).toHaveBeenCalled();
    });

    it("should expose only secret presence and never persist plaintext in localStorage", async () => {
      const adapter = new MockWebAdapter();
      await adapter.storeVaultSecret("ai/cloud_api_key", "secret_value");
      expect(await adapter.hasVaultSecret("ai/cloud_api_key")).toBe(true);
      expect(localStorage.getItem("liva_vault_ai/cloud_api_key")).toBeNull();

      await adapter.deleteVaultSecret("ai/cloud_api_key");
      expect(await adapter.hasVaultSecret("ai/cloud_api_key")).toBe(false);
    });

    it("should trigger gateway ready callback after timeout", () => {
      vi.useFakeTimers();
      const adapter = new MockWebAdapter();
      const callback = vi.fn();
      adapter.onGatewayReady(callback);
      expect(callback).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1000);
      expect(callback).toHaveBeenCalledWith(0, null);
      vi.useRealTimers();
    });

    it("should emulate cup:status, cup:pair_start, cup:pair_cancel, and cup:unpair in web preview mode", async () => {
      const adapter = new MockWebAdapter();
      const status = (await adapter.invokeBackend("native_ipc_call", {
        command: "cup:status",
        payload: {},
      })) as { enabled: boolean; running: boolean; pairedDevices: Array<{ deviceId: string }> };
      expect(status.enabled).toBe(true);
      expect(status.running).toBe(true);
      expect(status.pairedDevices).toHaveLength(1);

      const ticket = (await adapter.invokeBackend("native_ipc_call", {
        command: "cup:pair_start",
        payload: { host: "192.168.1.9" },
      })) as { code: string; qrUri: string; expiresInSecs: number };
      expect(ticket.code).toMatch(/^\d{3}-\d{3}$/);
      expect(ticket.qrUri).toContain("host=192.168.1.9");
      expect(ticket.expiresInSecs).toBe(120);

      const cancel = (await adapter.invokeBackend("native_ipc_call", {
        command: "cup:pair_cancel",
        payload: {},
      })) as { cancelled: boolean; wasOpen: boolean };
      expect(cancel).toEqual({ cancelled: true, wasOpen: true });

      const unpairOne = (await adapter.invokeBackend("native_ipc_call", {
        command: "cup:unpair",
        payload: { deviceId: "cup-pi-desk-01" },
      })) as { unpaired: boolean; removedDeviceIds: string[] };
      expect(unpairOne.unpaired).toBe(true);
      expect(unpairOne.removedDeviceIds).toEqual(["cup-pi-desk-01"]);

      const unpairAll = (await adapter.invokeBackend("native_ipc_call", {
        command: "cup:unpair",
        payload: { all: true },
      })) as { unpaired: boolean; removedDeviceIds: string[] };
      expect(unpairAll.unpaired).toBe(true);
      expect(unpairAll.removedDeviceIds).toEqual([]);
    });
  });

  describe("TauriAdapter", () => {
    it("should initialize with tauri name", () => {
      const adapter = new TauriAdapter();
      expect(adapter.platformName).toBe("tauri");
    });

    it("should return window size", async () => {
      const adapter = new TauriAdapter();
      const size = await adapter.getWindowSize();
      expect(size).toHaveProperty("width");
      expect(size).toHaveProperty("height");
    });

    it("should invoke toggle_ghost_mode in toggleGhostMode", async () => {
      const adapter = new TauriAdapter();
      await adapter.toggleGhostMode(true);
      expect(mockInvoke).toHaveBeenCalledWith("toggle_ghost_mode", { enabled: true });
    });

    it("should handle error in toggleGhostMode gracefully", async () => {
      const adapter = new TauriAdapter();
      mockInvoke.mockRejectedValueOnce(new Error("Invoking error"));
      await expect(adapter.toggleGhostMode(true)).resolves.not.toThrow();
    });

    it("should call Window hide in minimizeToTray", async () => {
      const adapter = new TauriAdapter();
      await adapter.minimizeToTray();
      expect(mockHide).toHaveBeenCalled();
    });

    it("should handle error in minimizeToTray gracefully", async () => {
      const adapter = new TauriAdapter();
      mockHide.mockImplementationOnce(() => {
        throw new Error("Window hide error");
      });
      await expect(adapter.minimizeToTray()).resolves.not.toThrow();
    });

    it("should call process exit in quitApp", async () => {
      const adapter = new TauriAdapter();
      await adapter.quitApp();
      expect(mockExit).toHaveBeenCalledWith(0);
    });

    it("should handle error in quitApp gracefully", async () => {
      const adapter = new TauriAdapter();
      mockExit.mockImplementationOnce(() => {
        throw new Error("Process exit error");
      });
      await expect(adapter.quitApp()).resolves.not.toThrow();
    });

    it("should query vault secret presence without reading plaintext", async () => {
      const adapter = new TauriAdapter();
      mockInvoke.mockResolvedValue(true);
      const present = await adapter.hasVaultSecret("ai/cloud_api_key");
      expect(mockInvoke).toHaveBeenCalledWith("vault_secret_present", {
        key: "ai/cloud_api_key",
      });
      expect(present).toBe(true);
    });

    it("should report missing presence when Stronghold cannot be queried", async () => {
      const adapter = new TauriAdapter();
      mockInvoke.mockRejectedValueOnce(new Error("Read vault error"));
      expect(await adapter.hasVaultSecret("ai/cloud_api_key")).toBe(false);
    });

    it("should store vault secret using the write-only command", async () => {
      const adapter = new TauriAdapter();
      await adapter.storeVaultSecret("ai/cloud_api_key", "my_val");
      expect(mockInvoke).toHaveBeenCalledWith("store_vault_secret", {
        key: "ai/cloud_api_key",
        value: "my_val",
      });
    });

    it("should propagate vault write failures so UI cannot claim false success", async () => {
      const adapter = new TauriAdapter();
      mockInvoke.mockRejectedValueOnce(new Error("Write vault error"));
      await expect(
        adapter.storeVaultSecret("ai/cloud_api_key", "my_val"),
      ).rejects.toThrow("Write vault error");
    });

    it("should delete vault secret using the dedicated command", async () => {
      const adapter = new TauriAdapter();
      await adapter.deleteVaultSecret("ai/cloud_api_key");
      expect(mockInvoke).toHaveBeenCalledWith("delete_vault_secret", {
        key: "ai/cloud_api_key",
      });
    });

    it("should call invokeBackend via invoke", async () => {
      const adapter = new TauriAdapter();
      mockInvoke.mockResolvedValue("res");
      const res = await adapter.invokeBackend("cmd", { a: 1 });
      expect(mockInvoke).toHaveBeenCalledWith("cmd", { a: 1 });
      expect(res).toBe("res");
    });

    it("should propagate error in invokeBackend rather than swallowing to null", async () => {
      const adapter = new TauriAdapter();
      mockInvoke.mockRejectedValueOnce(new Error("Invoke backend error"));
      await expect(adapter.invokeBackend("cmd", { a: 1 })).rejects.toThrow("Invoke backend error");
    });

    it("should subscribe to event onGatewayReady", async () => {
      const adapter = new TauriAdapter();
      const callback = vi.fn();
      mockListen.mockImplementation((event, cb) => {
        cb({ payload: { port: 1234, token: "tok" } });
        return Promise.resolve(() => {});
      });

      adapter.onGatewayReady(callback);
      
      // Wait for dynamic import/promise chain
      await new Promise(resolve => setTimeout(resolve, 0));
      
      expect(mockListen).toHaveBeenCalledWith("gateway-ready", expect.any(Function));
      expect(callback).toHaveBeenCalledWith(1234, "tok");
    });

    it("should handle error in onGatewayReady gracefully", async () => {
      const adapter = new TauriAdapter();
      const callback = vi.fn();
      mockListen.mockImplementationOnce(() => {
        return Promise.reject(new Error("Listen error"));
      });

      adapter.onGatewayReady(callback);
      await new Promise(resolve => setTimeout(resolve, 0));
      expect(callback).not.toHaveBeenCalled();
    });
  });

  describe("detectPlatform", () => {
    it("should return TauriAdapter if window.__TAURI_INTERNALS__ is set", () => {
      const originalTauri = (window as any).__TAURI_INTERNALS__;
      (window as any).__TAURI_INTERNALS__ = {};
      const adapter = detectPlatform();
      expect(adapter).toBeInstanceOf(TauriAdapter);
      (window as any).__TAURI_INTERNALS__ = originalTauri;
    });

    it("should return MockWebAdapter if window.__TAURI_INTERNALS__ is not set", () => {
      const originalTauri = (window as any).__TAURI_INTERNALS__;
      delete (window as any).__TAURI_INTERNALS__;
      const adapter = detectPlatform();
      expect(adapter).toBeInstanceOf(MockWebAdapter);
      if (originalTauri) {
        (window as any).__TAURI_INTERNALS__ = originalTauri;
      }
    });
  });
});
