import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";

const { createAppMock, appMock, detectPlatformMock, loggerMock } = vi.hoisted(() => {
  const app = {
    config: {
      errorHandler: undefined as ((err: unknown, instance: unknown, info: string) => void) | undefined,
      warnHandler: undefined as ((msg: string, instance: unknown, trace: string) => void) | undefined,
    },
    provide: vi.fn(),
    mount: vi.fn(),
  };
  return {
    appMock: app,
    createAppMock: vi.fn(() => app),
    detectPlatformMock: vi.fn(() => ({ platformName: "tauri" })),
    loggerMock: {
      error: vi.fn(),
      warn: vi.fn(),
      info: vi.fn(),
      debug: vi.fn(),
    },
  };
});

vi.mock("vue", async (importOriginal) => {
  const actual = await importOriginal<typeof import("vue")>();
  return {
    ...actual,
    createApp: createAppMock,
  };
});

vi.mock("../src/DashboardApp.vue", () => ({ default: { name: "DashboardApp" } }));
vi.mock("../src/WidgetApp.vue", () => ({ default: { name: "WidgetApp" } }));
vi.mock("../src/dashboard.css", () => ({}));
vi.mock("../src/style.css", () => ({}));
vi.mock("../src/uno", () => ({}));
vi.mock("../src/platform", () => ({ detectPlatform: detectPlatformMock }));
vi.mock("../src/utils/logger", () => ({ logger: loggerMock }));

describe("dashboard-main.ts & widget-main.ts entrypoints", () => {
  const listeners: Record<string, EventListener> = {};

  beforeEach(() => {
    vi.resetModules();
    vi.clearAllMocks();
    appMock.config.errorHandler = undefined;
    appMock.config.warnHandler = undefined;
    for (const k of Object.keys(listeners)) delete listeners[k];
    vi.spyOn(window, "addEventListener").mockImplementation((type: string, cb: EventListenerOrEventListenerObject) => {
      if (typeof cb === "function") listeners[type] = cb;
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("boots dashboard-main with handlers, window listeners, platform provide, and mount(#app)", async () => {
    await import("../src/dashboard-main");

    expect(createAppMock).toHaveBeenCalledTimes(1);
    expect(appMock.provide).toHaveBeenCalledWith("platform", { platformName: "tauri" });
    expect(appMock.mount).toHaveBeenCalledWith("#app");

    const boom = new Error("dash crash");
    appMock.config.errorHandler!(boom, null, "render");
    expect(loggerMock.error).toHaveBeenCalledWith("DashboardVue", "Global dashboard error:", boom, "info:", "render");

    appMock.config.warnHandler!("dash warn", null, "trace1");
    expect(loggerMock.warn).toHaveBeenCalledWith("DashboardVue", "Warning:", "dash warn", "trace:", "trace1");

    listeners.error({ error: boom, message: "fallback" } as unknown as Event);
    listeners.error({ error: undefined, message: "msg only" } as unknown as Event);
    listeners.unhandledrejection({ reason: "rejected" } as unknown as Event);
    expect(loggerMock.error).toHaveBeenCalledWith("DashboardWindow", "Uncaught window error:", boom, expect.any(Object));
    expect(loggerMock.error).toHaveBeenCalledWith("DashboardWindow", "Uncaught window error:", "msg only", expect.any(Object));
    expect(loggerMock.error).toHaveBeenCalledWith("DashboardWindow", "Unhandled promise rejection:", "rejected");
  });

  it("boots widget-main with handlers, window listeners, platform provide, and mount(#app)", async () => {
    await import("../src/widget-main");

    expect(createAppMock).toHaveBeenCalledTimes(1);
    expect(appMock.provide).toHaveBeenCalledWith("platform", { platformName: "tauri" });
    expect(appMock.mount).toHaveBeenCalledWith("#app");

    const boom = new Error("widget crash");
    appMock.config.errorHandler!(boom, null, "setup");
    expect(loggerMock.error).toHaveBeenCalledWith("WidgetVue", "Global widget error:", boom, "info:", "setup");

    appMock.config.warnHandler!("widget warn", null, "trace2");
    expect(loggerMock.warn).toHaveBeenCalledWith("WidgetVue", "Warning:", "widget warn", "trace:", "trace2");

    listeners.error({ error: boom, message: "fallback" } as unknown as Event);
    listeners.error({ error: undefined, message: "widget msg" } as unknown as Event);
    listeners.unhandledrejection({ reason: "widget rej" } as unknown as Event);
    expect(loggerMock.error).toHaveBeenCalledWith("WidgetWindow", "Uncaught window error:", boom, expect.any(Object));
    expect(loggerMock.error).toHaveBeenCalledWith("WidgetWindow", "Uncaught window error:", "widget msg", expect.any(Object));
    expect(loggerMock.error).toHaveBeenCalledWith("WidgetWindow", "Unhandled promise rejection:", "widget rej");
  });
});
