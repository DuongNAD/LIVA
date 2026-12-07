import { nextTick, ref } from "vue";
import { mount } from "@vue/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

interface MockSystemStatus {
  osStats?: {
    cpuUsage?: number | null;
    livaCpuUsage?: number | null;
    gpuUsage?: number | null;
  };
  healthChecks?: {
    vramGuard?: {
      isYielded?: boolean;
    };
  };
}

const initMock = vi.fn();
const sendMsgMock = vi.fn();
const systemStatusRef = ref<MockSystemStatus | null>(null);

vi.mock("../../src/composables/useGateway", () => ({
  useGateway: () => ({
    init: initMock,
    sendMsg: sendMsgMock,
    systemStatus: systemStatusRef,
    userProfile: ref(null),
  }),
}));

import ResourceMeter from "../../src/components/ResourceMeter.vue";

describe("ResourceMeter.vue (D28 — chốt hiển thị qua watch thay vì side effect trong computed)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    systemStatusRef.value = null;
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("ẩn khi chưa có osStats, bật ngay khi nhận đáp ứng đầu và giữ trạng thái hiển thị nếu osStats tạm mất", async () => {
    const wrapper = mount(ResourceMeter);

    // Chưa nhận đáp ứng nào -> không render dải toàn `--`
    expect(wrapper.find(".resource-meter").exists()).toBe(false);
    expect(initMock).toHaveBeenCalledTimes(1);
    expect(sendMsgMock).toHaveBeenCalledTimes(1);
    expect(sendMsgMock).toHaveBeenCalledWith("get_system_status");

    // Poll đều mỗi 2000 ms
    vi.advanceTimersByTime(2000);
    expect(sendMsgMock).toHaveBeenCalledTimes(2);

    // Nhận đáp ứng đầu tiên (GPU null phải hiện `--`, không quy về 0%)
    systemStatusRef.value = {
      osStats: { cpuUsage: 88, livaCpuUsage: 3, gpuUsage: null },
      healthChecks: { vramGuard: { isYielded: false } },
    };
    await nextTick();

    const meter = wrapper.get(".resource-meter");
    expect(meter.classes()).not.toContain("nhuong");
    expect(wrapper.find(".co-nhuong").exists()).toBe(false);
    const values = wrapper.findAll(".so").map((el) => el.text());
    expect(values).toEqual(["88%", "3%", "--"]);

    // Governor nhường máy -> thêm class `.nhuong` và biểu tượng ⏬
    systemStatusRef.value = {
      osStats: { cpuUsage: 94, livaCpuUsage: 2, gpuUsage: 67 },
      healthChecks: { vramGuard: { isYielded: true } },
    };
    await nextTick();
    expect(wrapper.get(".resource-meter").classes()).toContain("nhuong");
    expect(wrapper.find(".co-nhuong").exists()).toBe(true);
    expect(wrapper.findAll(".so").map((el) => el.text())).toEqual(["94%", "2%", "67%"]);

    // Nếu `systemStatus` tạm về null sau khi đã từng nhận số -> vẫn giữ dải (chốt `daNhanSo`), hiện `--`
    systemStatusRef.value = null;
    await nextTick();
    expect(wrapper.find(".resource-meter").exists()).toBe(true);
    expect(wrapper.findAll(".so").map((el) => el.text())).toEqual(["--", "--", "--"]);

    // Unmount phải dọn interval poll
    wrapper.unmount();
    vi.advanceTimersByTime(6000);
    expect(sendMsgMock).toHaveBeenCalledTimes(2);
  });

  it("hiển thị ngay lúc mount nếu gateway.systemStatus đã có osStats sẵn (watch immediate)", () => {
    systemStatusRef.value = {
      osStats: { cpuUsage: 42, livaCpuUsage: 1, gpuUsage: 15 },
    };

    const wrapper = mount(ResourceMeter);
    expect(wrapper.find(".resource-meter").exists()).toBe(true);
    expect(wrapper.findAll(".so").map((el) => el.text())).toEqual(["42%", "1%", "15%"]);
    wrapper.unmount();
  });
});
