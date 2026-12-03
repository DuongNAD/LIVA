import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();

vi.mock("../../src/platform", () => ({
  detectPlatform: () => ({
    platformName: "tauri",
    invokeBackend: (...args: unknown[]) => invokeMock(...args),
  }),
}));

import { useSkillStore, type StoredSkill } from "../../src/components/dashboard/skills/useSkillStore";

describe("useSkillStore.ts — D30 branch coverage (race condition, non-array fallback, non-Error catch)", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("bỏ qua kết quả trễ và lỗi trễ khi một lượt load() mới hơn đã được gọi", async () => {
    let resolveFirst!: (val: unknown) => void;
    let rejectSecond!: (err: unknown) => void;
    let resolveThird!: (val: unknown) => void;

    invokeMock
      .mockImplementationOnce(() => new Promise((resolve) => { resolveFirst = resolve; }))
      .mockImplementationOnce(() => new Promise((_resolve, reject) => { rejectSecond = reject; }))
      .mockImplementationOnce(() => new Promise((resolve) => { resolveThird = resolve; }));

    const store = useSkillStore();
    const p1 = store.load();
    const p2 = store.load();
    const p3 = store.load();

    expect(store.loading.value).toBe(true);

    // Lượt 1 trả muộn sau khi lượt 3 đã bắt đầu -> phải bị bỏ qua, loading vẫn true
    resolveFirst({ skills: [{ skillId: "old", name: "Cũ", description: "", dirPath: "/", currentVersionId: 1, updatedAt: 1 }] });
    await p1;
    expect(store.storeSkills.value).toEqual([]);
    expect(store.loading.value).toBe(true);

    // Lượt 2 lỗi muộn sau khi lượt 3 đã bắt đầu -> phải bị bỏ qua, không ghi error
    rejectSecond(new Error("stale error"));
    await p2;
    expect(store.error.value).toBeNull();
    expect(store.loading.value).toBe(true);

    // Lượt 3 (mới nhất) thành công -> cập nhật danh sách và tắt loading
    const latest: StoredSkill[] = [
      { skillId: "new", name: "Mới", description: "desc", dirPath: "/s", currentVersionId: 2, updatedAt: 2 },
    ];
    resolveThird({ skills: latest });
    await p3;
    expect(store.storeSkills.value).toEqual(latest);
    expect(store.error.value).toBeNull();
    expect(store.loading.value).toBe(false);
  });

  it("rơi về mảng rỗng khi phản hồi không phải mảng skills và nhận chuỗi lỗi không phải Error", async () => {
    const store = useSkillStore();

    invokeMock.mockResolvedValueOnce(null);
    await store.load();
    expect(store.storeSkills.value).toEqual([]);
    expect(store.error.value).toBeNull();
    expect(store.loading.value).toBe(false);

    invokeMock.mockRejectedValueOnce("IPC forbidden");
    await store.load();
    expect(store.error.value).toBe("IPC forbidden");
    expect(store.storeSkills.value).toEqual([]);
    expect(store.loading.value).toBe(false);
  });
});
