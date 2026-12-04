import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { ref } from "vue";

vi.mock("/liva-logo.png", () => ({ default: "liva-logo.png" }));

const minimizeMock = vi.fn();
const maximizeMock = vi.fn();
const unmaximizeMock = vi.fn();
const hideMock = vi.fn();
const isMaximizedMock = vi.fn();

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    minimize: () => minimizeMock(),
    maximize: () => maximizeMock(),
    unmaximize: () => unmaximizeMock(),
    hide: () => hideMock(),
    isMaximized: () => isMaximizedMock(),
  }),
}));

vi.mock("../../src/composables/useI18n", () => ({
  useI18n: () => ({
    t: (key: string) => key,
    currentLang: ref("vi-VN"),
  }),
}));

import TitleBar from "../../src/components/dashboard/TitleBar.vue";

describe("TitleBar.vue — theme persistence & Tauri window controls", () => {
  let appRoot: HTMLDivElement;

  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    document.documentElement.removeAttribute("data-theme");
    document.body.removeAttribute("data-theme");
    appRoot = document.createElement("div");
    appRoot.id = "app";
    document.body.appendChild(appRoot);
    isMaximizedMock.mockResolvedValue(false);
  });

  afterEach(() => {
    appRoot.remove();
    document.documentElement.removeAttribute("data-theme");
    document.body.removeAttribute("data-theme");
  });

  it("restores saved light theme on mount and toggles light/dark theme across document, body, #app, and localStorage", async () => {
    localStorage.setItem("dashboard_theme", "light");
    const wrapper = mount(TitleBar);

    expect(document.documentElement.getAttribute("data-theme")).toBe("light");
    expect(document.body.getAttribute("data-theme")).toBe("light");
    expect(appRoot.getAttribute("data-theme")).toBe("light");

    const themeBtn = wrapper.findAll(".titlebar-btn")[0];
    expect(themeBtn.attributes("title")).toBe("tb_theme_dark");

    // Toggle to dark -> removes data-theme everywhere
    await themeBtn.trigger("click");
    expect(localStorage.getItem("dashboard_theme")).toBe("dark");
    expect(document.documentElement.hasAttribute("data-theme")).toBe(false);
    expect(document.body.hasAttribute("data-theme")).toBe(false);
    expect(appRoot.hasAttribute("data-theme")).toBe(false);
    expect(themeBtn.attributes("title")).toBe("tb_theme_light");

    // Toggle back to light -> re-applies data-theme="light"
    await themeBtn.trigger("click");
    expect(localStorage.getItem("dashboard_theme")).toBe("light");
    expect(document.documentElement.getAttribute("data-theme")).toBe("light");
    expect(appRoot.getAttribute("data-theme")).toBe("light");

    wrapper.unmount();
  });

  it("calls minimize, toggles maximize/unmaximize based on isMaximized(), and hides window on close", async () => {
    const wrapper = mount(TitleBar);
    const [, minBtn, maxBtn, closeBtn] = wrapper.findAll(".titlebar-btn");

    await minBtn.trigger("click");
    await flushPromises();
    expect(minimizeMock).toHaveBeenCalledTimes(1);

    // Not maximized -> maximize()
    isMaximizedMock.mockResolvedValueOnce(false);
    await maxBtn.trigger("click");
    await flushPromises();
    expect(maximizeMock).toHaveBeenCalledTimes(1);
    expect(unmaximizeMock).not.toHaveBeenCalled();

    // Already maximized -> unmaximize()
    isMaximizedMock.mockResolvedValueOnce(true);
    await maxBtn.trigger("click");
    await flushPromises();
    expect(unmaximizeMock).toHaveBeenCalledTimes(1);

    // Close button hides dashboard window instead of quitting app
    await closeBtn.trigger("click");
    await flushPromises();
    expect(hideMock).toHaveBeenCalledTimes(1);

    wrapper.unmount();
  });

  it("handles Tauri window errors silently without throwing in browser preview mode", async () => {
    minimizeMock.mockRejectedValueOnce(new Error("no tauri window"));
    isMaximizedMock.mockRejectedValueOnce(new Error("no tauri window"));
    hideMock.mockRejectedValueOnce(new Error("no tauri window"));

    const wrapper = mount(TitleBar);
    const [, minBtn, maxBtn, closeBtn] = wrapper.findAll(".titlebar-btn");

    await minBtn.trigger("click");
    await flushPromises();
    await maxBtn.trigger("click");
    await flushPromises();
    await closeBtn.trigger("click");
    await flushPromises();

    expect(minimizeMock).toHaveBeenCalledTimes(1);
    expect(isMaximizedMock).toHaveBeenCalledTimes(1);
    expect(hideMock).toHaveBeenCalledTimes(1);
    wrapper.unmount();
  });
});
