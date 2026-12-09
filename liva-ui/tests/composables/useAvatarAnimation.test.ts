import { describe, it, expect, vi } from "vitest";
import * as THREE from "three";
import {
  useAvatarAnimation,
  computeBlendspaceWeights,
  computeStrideScale,
  measureClipPhaseOffset,
  type ControlledBone,
  WALK_SPEED,
  RUN_SPEED,
  STRIDE_LENGTH,
  STRIDE_HZ,
  REFERENCE_AVATAR_SCALE,
  REFERENCE_VIEW_WIDTH,
} from "../../src/composables/useAvatarAnimation";

/** VRM giả: ghi lại góc xoay đã áp lên từng xương humanoid */
function makeVRM() {
  const nodes = new Map<string, { rotation: { x: number; y: number; z: number } }>();
  const getNormalizedBoneNode = vi.fn((name: string) => {
    if (!nodes.has(name)) nodes.set(name, { rotation: { x: 0, y: 0, z: 0 } });
    return nodes.get(name)!;
  });
  return { vrm: { humanoid: { getNormalizedBoneNode } } as never, nodes, getNormalizedBoneNode };
}

/** Chạy n giây với bước cố định */
function advance(anim: ReturnType<typeof useAvatarAnimation>, vrm: never | null, seconds: number) {
  for (let t = 0; t < seconds; t += 1 / 60) anim.update(vrm, 1 / 60);
}

describe("useAvatarAnimation", () => {
  it("mặc định ở trạng thái idle và đổi được trạng thái", () => {
    const anim = useAvatarAnimation();
    expect(anim.getState()).toBe("idle");
    anim.setState("walk");
    expect(anim.getState()).toBe("walk");
  });

  it("không vỡ khi chưa có VRM", () => {
    const anim = useAvatarAnimation();
    anim.setState("run");
    expect(() => advance(anim, null, 1)).not.toThrow();
    // Tư thế vẫn được tính, chỉ là chưa có chỗ để áp
    expect(Object.keys(anim.debugPose()).length).toBeGreaterThan(0);
  });

  it("áp góc xoay lên xương humanoid của VRM", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes, getNormalizedBoneNode } = makeVRM();

    anim.setState("walk");
    advance(anim, vrm, 0.6);

    expect(getNormalizedBoneNode).toHaveBeenCalledWith("leftUpperLeg");
    expect(getNormalizedBoneNode).toHaveBeenCalledWith("rightUpperArm");

    const leg = nodes.get("leftUpperLeg")!;
    expect(Math.abs(leg.rotation.x)).toBeGreaterThan(0.05); // chân có vung thật
  });

  it("buông tay xuống khi đứng yên, không giơ lên trời", () => {
    // Từng có lỗi đảo dấu làm nhân vật đứng giơ hai tay như đầu hàng.
    // VRM: tay trái ở +X nên z ÂM là hạ xuống; tay phải ở −X nên z DƯƠNG là hạ xuống.
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    advance(anim, vrm, 1);

    const left = nodes.get("leftUpperArm")!.rotation.z;
    const right = nodes.get("rightUpperArm")!.rotation.z;

    expect(left).toBeLessThan(-0.9);
    expect(right).toBeGreaterThan(0.9);
    // Hai tay phải đối xứng nhau
    expect(left).toBeCloseTo(-right, 5);
  });

  it("giữ tay buông trong suốt lúc đi và chạy", () => {
    for (const state of ["walk", "run"] as const) {
      const anim = useAvatarAnimation();
      const { vrm, nodes } = makeVRM();
      anim.setState(state);
      for (let i = 0; i < 300; i++) {
        anim.update(vrm, 1 / 60);
        expect(nodes.get("leftUpperArm")!.rotation.z).toBeLessThan(0);
        expect(nodes.get("rightUpperArm")!.rotation.z).toBeGreaterThan(0);
      }
    }
  });

  it("KHÔNG đụng vào cột sống, cổ và đầu — phần đó do use3DModel giữ", () => {
    const anim = useAvatarAnimation();
    const { vrm, getNormalizedBoneNode } = makeVRM();

    anim.setState("run");
    advance(anim, vrm, 1);

    const touched = getNormalizedBoneNode.mock.calls.map((c) => c[0]);
    expect(touched).not.toContain("spine");
    expect(touched).not.toContain("chest");
    expect(touched).not.toContain("neck");
    expect(touched).not.toContain("head");
  });

  it("hai chân bước đối pha nhau", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    anim.setState("walk");

    // Bỏ qua quãng crossfade để đọc đúng tư thế bước
    advance(anim, vrm, 0.5);

    let sawOpposite = false;
    for (let i = 0; i < 120; i++) {
      anim.update(vrm, 1 / 60);
      const left = nodes.get("leftUpperLeg")!.rotation.x;
      const right = nodes.get("rightUpperLeg")!.rotation.x;
      if (Math.abs(left) > 0.15 && Math.abs(right) > 0.15 && Math.sign(left) !== Math.sign(right)) {
        sawOpposite = true;
      }
    }
    expect(sawOpposite).toBe(true);
  });

  it("không bao giờ bẻ ngược đầu gối", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();

    for (const state of ["walk", "run", "jump"] as const) {
      anim.setState(state);
      for (let i = 0; i < 200; i++) {
        anim.update(vrm, 1 / 60);
        // Quy ước: lowerLeg.x dương = gập gối ra sau. Âm nghĩa là gối bẻ ngược.
        expect(nodes.get("leftLowerLeg")!.rotation.x).toBeGreaterThanOrEqual(0);
        expect(nodes.get("rightLowerLeg")!.rotation.x).toBeGreaterThanOrEqual(0);
      }
    }
  });

  it("chạy vung chân mạnh hơn đi bộ", () => {
    const peak = (state: "walk" | "run") => {
      const anim = useAvatarAnimation();
      const { vrm, nodes } = makeVRM();
      anim.setState(state);
      advance(anim, vrm, 0.5); // qua crossfade
      let max = 0;
      for (let i = 0; i < 240; i++) {
        anim.update(vrm, 1 / 60);
        max = Math.max(max, Math.abs(nodes.get("leftUpperLeg")!.rotation.x));
      }
      return max;
    };
    expect(peak("run")).toBeGreaterThan(peak("walk"));
  });

  it("chuyển trạng thái mượt chứ không nhảy cóc", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();

    anim.setState("run");
    advance(anim, vrm, 1);
    const beforeSwitch = nodes.get("leftUpperLeg")!.rotation.x;

    anim.setState("idle");
    anim.update(vrm, 1 / 60); // đúng một khung hình sau khi đổi
    const justAfter = nodes.get("leftUpperLeg")!.rotation.x;

    // Một khung hình chỉ được đi một phần nhỏ quãng đường về tư thế đứng
    expect(Math.abs(justAfter - beforeSwitch)).toBeLessThan(0.35);

    advance(anim, vrm, 1); // hết crossfade thì mới về gần 0
    expect(Math.abs(nodes.get("leftUpperLeg")!.rotation.x)).toBeLessThan(0.05);
  });

  it("vẫy tay tác động lên tay phải rồi tự kết thúc", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();

    advance(anim, vrm, 0.4);
    const armAtRest = nodes.get("rightUpperArm")!.rotation.z;

    anim.playGesture("wave");
    advance(anim, vrm, 0.8); // giữa cử chỉ
    const armWaving = nodes.get("rightUpperArm")!.rotation.z;
    expect(Math.abs(armWaving - armAtRest)).toBeGreaterThan(0.3);

    advance(anim, vrm, 1.4); // qua hết 1,6 s
    expect(nodes.get("rightUpperArm")!.rotation.z).toBeCloseTo(armAtRest, 1);
  });

  it("vẫy được cả khi đang đi", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    anim.setState("walk");
    advance(anim, vrm, 0.5);

    anim.playGesture("wave");
    advance(anim, vrm, 0.6);

    // Tay phải giơ lên vẫy (z âm = giơ lên), chân vẫn bước
    expect(nodes.get("rightUpperArm")!.rotation.z).toBeLessThan(-1.2);
    let legMoved = false;
    for (let i = 0; i < 60; i++) {
      anim.update(vrm, 1 / 60);
      if (Math.abs(nodes.get("leftUpperLeg")!.rotation.x) > 0.15) legMoved = true;
    }
    expect(legMoved).toBe(true);
  });

  it("giữ tư thế inspect nghiêng người và chỉ tay mà không đảo dấu tay chân", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();

    anim.setInspecting(true);
    advance(anim, vrm, 3);

    expect(nodes.get("hips")!.rotation.x).toBeLessThan(-0.08);
    expect(nodes.get("rightUpperArm")!.rotation.x).toBeLessThan(-0.6);
    expect(nodes.get("leftUpperArm")!.rotation.z).toBeLessThan(0);
    expect(nodes.get("rightUpperArm")!.rotation.z).toBeGreaterThan(0);
    expect(nodes.get("leftLowerLeg")!.rotation.x).toBeGreaterThanOrEqual(0);
    expect(nodes.get("rightLowerLeg")!.rotation.x).toBeGreaterThanOrEqual(0);
  });

  it("lắc người phủ định khi tool lỗi rồi tự trở về tư thế nền", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();

    anim.playGesture("shake");
    advance(anim, vrm, 0.45);
    expect(Math.abs(nodes.get("hips")!.rotation.y)).toBeGreaterThan(0.04);

    advance(anim, vrm, 1.7);
    expect(Math.abs(nodes.get("hips")!.rotation.y)).toBeLessThan(0.01);
  });

  it("reset đưa về idle", () => {
    const anim = useAvatarAnimation();
    anim.setState("run");
    anim.playGesture("wave");
    anim.reset();
    expect(anim.getState()).toBe("idle");
    expect(anim.debugPose()).toEqual({});
  });

  it("nhận đăng ký clip ngoài cho từng trạng thái", () => {
    const anim = useAvatarAnimation();
    expect(anim.hasClip("walk")).toBe(false);
    anim.registerClip("walk", { name: "mixamo-walk", duration: 1, tracks: {} });
    expect(anim.hasClip("walk")).toBe(true);
    expect(anim.hasClip("run")).toBe(false);
  });

  it("ưu tiên clip Mixamo và crossfade từ tư thế công thức thay vì giật khung hình", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    const angle = 1.2;
    const half = angle / 2;
    anim.registerClip("walk", {
      name: "mixamo-walk",
      duration: 1,
      tracks: {
        leftUpperLeg: {
          times: [0, 1],
          values: [Math.sin(half), 0, 0, Math.cos(half), Math.sin(half), 0, 0, Math.cos(half)],
        },
      },
    });

    advance(anim, vrm, 0.3);
    const before = nodes.get("leftUpperLeg")!.rotation.x;
    anim.setState("walk");
    anim.update(vrm, 1 / 60);
    const firstFrame = nodes.get("leftUpperLeg")!.rotation.x;
    expect(Math.abs(firstFrame - before)).toBeLessThan(0.2);

    advance(anim, vrm, 0.4);
    expect(nodes.get("leftUpperLeg")!.rotation.x).toBeCloseTo(angle, 2);
  });

  it("clip điều khiển cả cổ tay; không có clip thì cổ tay đứng yên", () => {
    // Thiếu cổ tay, bàn tay giữ góc T-pose khi clip gập khuỷu: chạy trông như tay gãy.
    const angle = 0.9;
    const half = angle / 2;
    const clipAnim = useAvatarAnimation();
    const withClip = makeVRM();
    clipAnim.registerClip("run", {
      name: "mixamo-run",
      duration: 1,
      tracks: {
        leftHand: {
          times: [0, 1],
          values: [0, 0, Math.sin(half), Math.cos(half), 0, 0, Math.sin(half), Math.cos(half)],
        },
      },
    });
    clipAnim.setState("run");
    advance(clipAnim, withClip.vrm, 1);
    expect(withClip.nodes.get("leftHand")!.rotation.z).toBeCloseTo(angle, 2);

    const procedural = useAvatarAnimation();
    const without = makeVRM();
    procedural.setState("run");
    advance(procedural, without.vrm, 1);
    const calls = without.getNormalizedBoneNode.mock.calls.map((call: unknown[]) => call[0]);
    expect(calls).not.toContain("leftHand");
    expect(calls).not.toContain("rightHand");
  });

  it("dùng clip wave đã retarget thay cho cử chỉ công thức khi có sẵn", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    const angle = -0.8;
    const half = angle / 2;
    anim.registerClip("wave", {
      name: "mixamo-wave",
      duration: 1,
      tracks: {
        rightUpperArm: {
          times: [0, 1],
          values: [Math.sin(half), 0, 0, Math.cos(half), Math.sin(half), 0, 0, Math.cos(half)],
        },
      },
    });

    anim.playGesture("wave");
    advance(anim, vrm, 0.4);

    expect(nodes.get("rightUpperArm")!.rotation.x).toBeCloseTo(angle, 2);
  });

  it("áp foot-plant IK cho clip walk để chân trụ không trượt khi root tiến lên", () => {
    const scene = new THREE.Group();
    const hips = new THREE.Object3D();
    const leftFoot = new THREE.Object3D();
    const rightFoot = new THREE.Object3D();
    leftFoot.position.set(-0.1, 0, 0);
    rightFoot.position.set(0.1, 0.08, 0);
    scene.add(hips);
    hips.add(leftFoot, rightFoot);
    const nodes = { hips, leftFoot, rightFoot };
    const vrm = {
      scene,
      humanoid: {
        getNormalizedBoneNode: (bone: keyof typeof nodes) => nodes[bone] ?? null,
      },
    } as never;
    const anim = useAvatarAnimation();
    anim.registerClip("walk", {
      name: "walk",
      duration: 1,
      tracks: { leftFoot: { times: [0], values: [0, 0, 0, 1] } },
    });
    anim.setState("walk");

    anim.update(vrm, 1 / 60);
    scene.position.x += 0.05;
    for (let frame = 0; frame < 20; frame++) anim.update(vrm, 1 / 60);

    // U30: Horizontal compensation is eliminated on hips to prevent sawtooth stutter,
    // confining FootPlant correction to vertical damping only.
    expect(hips.position.x).toBeCloseTo(0, 5);
  });

  it("chỉ duyệt lại đồ thị MỘT lần mỗi khung hình khi đặt bàn chân", () => {
    // U31(a): trước đây `applyFootPlant` gọi `scene.updateWorldMatrix(true, true)`
    // HAI lần — một trước khi đo bàn chân, một sau khi ghi `hips.position`.
    // Trên đồ thị 333 node của Liva.vrm đó là ~666 lần cập nhật ma trận mỗi
    // khung hình chỉ để đặt bàn chân. Lần thứ hai thừa: idle sway/blink/lookAt
    // chạy ngay sau đó và ghi đè rotation, spring bone của three-vrm tự lo ma
    // trận của nó, còn renderer thì gọi `updateMatrixWorld()` trước khi vẽ.
    const scene = new THREE.Group();
    const hips = new THREE.Object3D();
    const leftFoot = new THREE.Object3D();
    const rightFoot = new THREE.Object3D();
    leftFoot.position.set(-0.1, 0, 0);
    rightFoot.position.set(0.1, 0.08, 0);
    scene.add(hips);
    hips.add(leftFoot, rightFoot);
    const nodes = { hips, leftFoot, rightFoot };
    const vrm = {
      scene,
      humanoid: {
        getNormalizedBoneNode: (bone: keyof typeof nodes) => nodes[bone] ?? null,
      },
    } as never;
    const anim = useAvatarAnimation();
    anim.registerClip("walk", {
      name: "walk",
      duration: 1,
      tracks: { leftFoot: { times: [0], values: [0, 0, 0, 1] } },
    });
    anim.setState("walk");

    // Cho tích luỹ sai lệch để nhánh "có correction" thật sự chạy — nhánh đó
    // mới là chỗ từng có lần duyệt thứ hai.
    anim.update(vrm, 1 / 60);
    scene.position.x += 0.05;
    for (let frame = 0; frame < 10; frame++) anim.update(vrm, 1 / 60);

    const spy = vi.spyOn(scene, "updateWorldMatrix");
    anim.update(vrm, 1 / 60);

    // Đếm riêng lần duyệt TOÀN CÂY `(true, true)` — đó mới là lần đắt, chạm cả
    // 333 node. `getWorldPosition` cũng gọi `updateWorldMatrix`, nhưng dạng
    // `(true, false)`: chỉ đi ngược lên chuỗi cha, rẻ và không tránh được.
    const toanCay = spy.mock.calls.filter(([parents, children]) => parents === true && children === true);
    expect(toanCay).toHaveLength(1);
    spy.mockRestore();
  });

  it("LIVA_FOOT_PLANT = false tắt bù và trả hips về tư thế gốc", () => {
    const scene = new THREE.Group();
    const hips = new THREE.Object3D();
    const leftFoot = new THREE.Object3D();
    const rightFoot = new THREE.Object3D();
    leftFoot.position.set(-0.1, 0, 0);
    rightFoot.position.set(0.1, 0.08, 0);
    scene.add(hips);
    hips.add(leftFoot, rightFoot);
    const nodes = { hips, leftFoot, rightFoot };
    const vrm = {
      scene,
      humanoid: {
        getNormalizedBoneNode: (bone: keyof typeof nodes) => nodes[bone] ?? null,
      },
    } as never;
    const anim = useAvatarAnimation();
    anim.registerClip("walk", {
      name: "walk",
      duration: 1,
      tracks: { leftFoot: { times: [0], values: [0, 0, 0, 1] } },
    });
    anim.setState("walk");

    // Bật (mặc định) — hips không bị kéo lùi theo phương ngang (U30).
    anim.update(vrm, 1 / 60);
    scene.position.x += 0.05;
    for (let frame = 0; frame < 20; frame++) anim.update(vrm, 1 / 60);
    expect(hips.position.x).toBeCloseTo(0, 5);

    // Tắt — hips phải TRỞ VỀ 0, không đóng băng ở lượt bù cuối. Đây là phần
    // dễ sót nhất: chỉ `return` sớm thì độ lệch cuối cùng nằm lại vĩnh viễn và
    // trông như một lỗi khác hẳn, đủ để làm hỏng chính phép A/B.
    vi.stubGlobal("LIVA_FOOT_PLANT", false);
    try {
      anim.update(vrm, 1 / 60);
      expect(hips.position.x).toBeCloseTo(0, 5);

      // Và nó phải ĐỨNG YÊN ở đó dù root tiếp tục tiến.
      for (let frame = 0; frame < 20; frame++) {
        scene.position.x += 0.01;
        anim.update(vrm, 1 / 60);
      }
      expect(hips.position.x).toBeCloseTo(0, 5);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("blends the thinking clip under the inspect pointing pose", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    const angle = -0.55;
    const half = angle / 2;
    anim.registerClip("thinking", {
      name: "thinking",
      duration: 1,
      tracks: {
        leftUpperArm: {
          times: [0],
          values: [Math.sin(half), 0, 0, Math.cos(half)],
        },
      },
    });
    anim.setInspecting(true);

    advance(anim, vrm, 0.4);

    expect(nodes.get("leftUpperArm")!.rotation.x).toBeCloseTo(angle, 2);
    expect(nodes.get("rightUpperArm")!.rotation.x).toBeLessThan(-0.6);
  });

  it("plays the thinking arm clip without forcing the inspect pointing pose", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    const angle = -0.72;
    const half = angle / 2;
    anim.registerClip("thinking", {
      name: "thinking",
      duration: 1,
      tracks: {
        rightUpperArm: {
          times: [0],
          values: [Math.sin(half), 0, 0, Math.cos(half)],
        },
      },
    });

    anim.setThinking(true);
    advance(anim, vrm, 0.4);

    expect(nodes.get("rightUpperArm")!.rotation.x).toBeCloseTo(angle, 2);
    expect(nodes.get("rightUpperArm")!.rotation.z).toBeCloseTo(0, 2);
  });

  it("crossfades smoothly out of the thinking clip", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    const angle = -0.72;
    const half = angle / 2;
    anim.registerClip("thinking", {
      name: "thinking",
      duration: 1,
      tracks: {
        rightUpperArm: {
          times: [0],
          values: [Math.sin(half), 0, 0, Math.cos(half)],
        },
      },
    });
    anim.setThinking(true);
    advance(anim, vrm, 0.4);
    const thinkingPose = nodes.get("rightUpperArm")!.rotation.x;

    anim.setThinking(false);
    anim.update(vrm, 1 / 60);

    expect(Math.abs(nodes.get("rightUpperArm")!.rotation.x - thinkingPose)).toBeLessThan(0.1);
    advance(anim, vrm, 0.4);
    expect(nodes.get("rightUpperArm")!.rotation.x).toBeCloseTo(0, 1);
  });

  it("crossfades smoothly across clip walk, clip run and procedural idle", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    const constantClip = (name: string, angle: number) => {
      const half = angle / 2;
      return {
        name,
        duration: 1,
        tracks: {
          leftUpperLeg: {
            times: [0],
            values: [Math.sin(half), 0, 0, Math.cos(half)],
          },
        },
      };
    };
    anim.registerClip("walk", constantClip("walk", 0.9));
    anim.registerClip("run", constantClip("run", -0.9));
    anim.setState("walk");
    advance(anim, vrm, 0.5);

    const walkPose = nodes.get("leftUpperLeg")!.rotation.x;
    anim.setState("run");
    anim.update(vrm, 1 / 60);
    const firstRunFrame = nodes.get("leftUpperLeg")!.rotation.x;
    expect(Math.abs(firstRunFrame - walkPose)).toBeLessThan(0.2);
    advance(anim, vrm, 0.4);

    const runPose = nodes.get("leftUpperLeg")!.rotation.x;
    anim.setState("idle");
    anim.update(vrm, 1 / 60);
    expect(Math.abs(nodes.get("leftUpperLeg")!.rotation.x - runPose)).toBeLessThan(0.2);
  });

  it("scales procedural stride amplitude with real locomotion speed", () => {
    const peakStride = (motion: number) => {
      const anim = useAvatarAnimation();
      const { vrm, nodes } = makeVRM();
      anim.setState("walk");
      anim.setMotionWeight(motion);
      advance(anim, vrm, 0.5);
      let peak = 0;
      for (let i = 0; i < 120; i++) {
        anim.update(vrm, 1 / 60);
        peak = Math.max(peak, Math.abs(nodes.get("leftUpperLeg")!.rotation.x));
      }
      return peak;
    };

    expect(peakStride(0.2)).toBeLessThan(peakStride(1) * 0.45);
  });

  it("shifts and counter-rotates the pelvis once per stride cycle", () => {
    const anim = useAvatarAnimation();
    const { vrm, nodes } = makeVRM();
    anim.setState("walk");
    advance(anim, vrm, 0.5);

    let peakYaw = 0;
    let lateralDirectionChanges = 0;
    let previousDirection = 0;
    for (let i = 0; i < 57; i++) {
      anim.update(vrm, 1 / 60);
      const hips = nodes.get("hips")!.rotation;
      peakYaw = Math.max(peakYaw, Math.abs(hips.y));
      const direction = Math.abs(hips.z) < 0.002 ? previousDirection : Math.sign(hips.z);
      if (previousDirection !== 0 && direction !== previousDirection) lateralDirectionChanges++;
      previousDirection = direction;
    }

    expect(peakYaw).toBeGreaterThan(0.015);
    expect(lateralDirectionChanges).toBeGreaterThanOrEqual(1);
    expect(lateralDirectionChanges).toBeLessThanOrEqual(2);
  });

  it("chỉ điều khiển đúng bộ xương đã khai báo", () => {
    const anim = useAvatarAnimation();
    const { vrm, getNormalizedBoneNode } = makeVRM();
    anim.setState("walk");
    advance(anim, vrm, 1);

    const allowed: ControlledBone[] = [
      "leftUpperLeg", "leftLowerLeg", "leftFoot",
      "rightUpperLeg", "rightLowerLeg", "rightFoot",
      "leftUpperArm", "leftLowerArm", "leftHand",
      "rightUpperArm", "rightLowerArm", "rightHand",
      "hips",
    ];
    for (const call of getNormalizedBoneNode.mock.calls) {
      expect(allowed).toContain(call[0] as ControlledBone);
    }
  });

  describe("Distance-Based Stride Phase Calibration (Slice A2)", () => {
    it("độ dài bước walk được chuẩn hoá đúng WALK_SPEED / 1.05 và run đúng RUN_SPEED / 1.8 (D64 U33e)", () => {
      expect(STRIDE_LENGTH.walk).toBeCloseTo(WALK_SPEED / 1.05, 6);
      expect(STRIDE_LENGTH.run).toBeCloseTo(RUN_SPEED / 1.8, 6);
      expect(STRIDE_HZ.walk).toBe(1.05);
      expect(STRIDE_HZ.run).toBe(1.8);
    });

    it("stridePhase đóng băng khi currentSpeed == 0 (motionWeight == 0) dù state là walk", () => {
      const anim = useAvatarAnimation();
      anim.setState("walk");
      anim.setMotionWeight(0);
      expect(anim.getStridePhase()).toBe(0);

      anim.update(null, 0.5);
      expect(anim.getStridePhase()).toBe(0);
      expect(anim.stridePhase).toBe(0);
    });

    it("tần số bước ở steady-state WALK_SPEED (motionWeight = 1) khớp chính xác baseline 1.05 Hz", () => {
      const anim = useAvatarAnimation();
      anim.setState("walk");
      anim.setMotionWeight(1);

      // 1 giây ở 1.05 Hz = 1.05 * 2π = 2.1π radians = 0.1π mod 2π
      const dt = 1 / 60;
      for (let i = 0; i < 60; i++) {
        anim.update(null, dt);
      }
      const expectedPhase = (1.05 * Math.PI * 2) % (Math.PI * 2);
      expect(anim.getStridePhase()).toBeCloseTo(expectedPhase, 4);
    });

    it("stridePhase tăng tỉ lệ thuận với quãng đường di chuyển và motionWeight", () => {
      const animHalf = useAvatarAnimation();
      const animFull = useAvatarAnimation();
      animHalf.setState("walk");
      animHalf.setMotionWeight(0.5);
      animFull.setState("walk");
      animFull.setMotionWeight(1.0);

      animHalf.update(null, 0.1);
      animFull.update(null, 0.1);

      expect(animHalf.getStridePhase()).toBeCloseTo(animFull.getStridePhase() * 0.5, 5);
      expect(animHalf.getMotionWeight()).toBe(0.5);
      expect(animHalf.motionWeight).toBe(0.5);
      expect(animFull.getMotionWeight()).toBe(1.0);
    });

    it("reset() trả stridePhase về 0", () => {
      const anim = useAvatarAnimation();
      anim.setState("walk");
      anim.setMotionWeight(1);
      anim.update(null, 0.5);
      expect(anim.getStridePhase()).toBeGreaterThan(0);

      anim.reset();
      expect(anim.getStridePhase()).toBe(0);
      expect(anim.getMotionWeight()).toBe(1);
    });

    it("stridePhase KHÔNG tăng khi ở idle sau khi đã kết thúc crossfade dù motionWeight > 0", () => {
      const anim = useAvatarAnimation();
      anim.setState("run");
      anim.setMotionWeight(1);
      anim.update(null, 0.5);
      const phaseAfterRun = anim.getStridePhase();
      expect(phaseAfterRun).toBeGreaterThan(0);

      // Chuyển sang idle và cho trôi qua toàn bộ thời gian crossfade (0.28s)
      anim.setState("idle");
      anim.update(null, 0.5);
      const phaseAfterIdle = anim.getStridePhase();

      // Đặt motionWeight > 0 khi đang ở idle và cập nhật tiếp
      anim.setMotionWeight(0.8);
      anim.update(null, 0.5);
      // stridePhase phải giữ nguyên, không được tiếp tục quay theo previousState (run)
      expect(anim.getStridePhase()).toBe(phaseAfterIdle);
    });

    it("stridePhase KHÔNG tăng khi ở trạng thái jump", () => {
      const anim = useAvatarAnimation();
      anim.setState("walk");
      anim.setMotionWeight(1);
      anim.update(null, 0.2);
      const phaseBeforeJump = anim.getStridePhase();

      anim.setState("jump");
      // Trôi qua crossfade
      anim.update(null, 0.3);
      const phaseInJump = anim.getStridePhase();

      anim.update(null, 0.5);
      expect(anim.getStridePhase()).toBe(phaseInJump);
    });

    it("setMotionWeight xử lý an toàn các giá trị biên và NaN/Infinity", () => {
      const anim = useAvatarAnimation();

      anim.setMotionWeight(NaN);
      expect(anim.getMotionWeight()).toBe(0);

      anim.setMotionWeight(-0.5);
      expect(anim.getMotionWeight()).toBe(0);

      anim.setMotionWeight(1.5);
      expect(anim.getMotionWeight()).toBe(1);

      anim.setMotionWeight(Infinity);
      expect(anim.getMotionWeight()).toBe(0);
    });

    it("update() với delta âm hoặc NaN không làm hỏng đồng hồ nội bộ", () => {
      const anim = useAvatarAnimation();
      anim.setState("walk");
      anim.setMotionWeight(1);

      expect(() => {
        anim.update(null, -0.1);
        anim.update(null, NaN);
        anim.update(null, 5.0); // very large jump
      }).not.toThrow();

      expect(Number.isFinite(anim.getStridePhase())).toBe(true);
      expect(Number.isFinite(anim.getMotionWeight())).toBe(true);
    });

    it("chuyển tiếp run <-> walk duy trì tần số bước mượt mà không bị gián đoạn", () => {
      const anim = useAvatarAnimation();
      anim.setState("run");
      anim.setMotionWeight(1);
      anim.update(null, 1.0); // ổn định ở run

      // Đổi sang walk và đo tốc độ tăng stridePhase trong suốt crossfade
      anim.setState("walk");
      let prevPhase = anim.getStridePhase();
      const dt = 1 / 60;
      for (let step = 0; step < 20; step++) {
        anim.update(null, dt);
        const curPhase = anim.getStridePhase();
        const diff = (curPhase - prevPhase + Math.PI * 2) % (Math.PI * 2);
        // Tần số tương đương = diff / (dt * 2π). Phải nằm trong khoảng [1.0, 2.0] Hz
        const freqHz = diff / (dt * Math.PI * 2);
        expect(freqHz).toBeGreaterThanOrEqual(1.0);
        expect(freqHz).toBeLessThanOrEqual(2.0);
        prevPhase = curPhase;
      }
    });

    it("chuyển từ walk sang idle trả lại vị trí hips gốc cho footPlant", () => {
      const scene = new THREE.Group();
      const hips = new THREE.Object3D();
      const leftFoot = new THREE.Object3D();
      const rightFoot = new THREE.Object3D();
      leftFoot.position.set(-0.1, 0, 0);
      rightFoot.position.set(0.1, 0.08, 0);
      scene.add(hips);
      hips.add(leftFoot, rightFoot);
      const nodes = { hips, leftFoot, rightFoot };
      const vrm = {
        scene,
        humanoid: {
          getNormalizedBoneNode: (bone: keyof typeof nodes) => nodes[bone] ?? null,
        },
      } as never;

      const anim = useAvatarAnimation();
      anim.registerClip("walk", {
        name: "walk",
        duration: 1,
        tracks: { leftFoot: { times: [0], values: [0, 0, 0, 1] } },
      });

      anim.setState("walk");
      anim.update(vrm, 1 / 60);
      scene.position.x += 0.05;
      for (let frame = 0; frame < 10; frame++) anim.update(vrm, 1 / 60);

      // Chuyển sang idle
      anim.setState("idle");
      anim.update(vrm, 1 / 60);

      // Hips position phải được trả về rest position (0, 0, 0)
      expect(hips.position.x).toBeCloseTo(0, 5);
      expect(hips.position.y).toBeCloseTo(0, 5);
      expect(hips.position.z).toBeCloseTo(0, 5);
    });

    it("tự nhiên gập cẳng tay khi vung tay ra trước và ngửa/duỗi mắt cá chân khi bước", () => {
      const anim = useAvatarAnimation();
      const { vrm, nodes } = makeVRM();
      anim.setState("walk");
      advance(anim, vrm, 0.5); // qua crossfade

      let sawElbowFlex = false;
      let sawAnklePitchUp = false;
      let sawAnklePitchDown = false;

      for (let i = 0; i < 120; i++) {
        anim.update(vrm, 1 / 60);
        const leftElbow = nodes.get("leftLowerArm")!.rotation.x;
        const rightElbow = nodes.get("rightLowerArm")!.rotation.x;
        const leftFoot = nodes.get("leftFoot")!.rotation.x;

        if (leftElbow < -0.1 || rightElbow < -0.1) sawElbowFlex = true;
        if (leftFoot > 0.05) sawAnklePitchUp = true;
        if (leftFoot < -0.05) sawAnklePitchDown = true;
      }

      expect(sawElbowFlex).toBe(true);
      expect(sawAnklePitchUp).toBe(true);
      expect(sawAnklePitchDown).toBe(true);
    });

    it("nhấp nhô trọng tâm hông (pelvis vertical bobbing) 2x theo nhịp bước trong procedural walk", () => {
      const scene = new THREE.Group();
      const hips = new THREE.Object3D();
      scene.add(hips);
      const nodes = { hips };
      const vrm = {
        scene,
        humanoid: {
          getNormalizedBoneNode: (bone: keyof typeof nodes) => nodes[bone] ?? null,
        },
      } as never;

      const anim = useAvatarAnimation();
      anim.setState("walk");

      const yPositions: number[] = [];
      for (let i = 0; i < 120; i++) {
        anim.update(vrm, 1 / 60);
        yPositions.push(hips.position.y);
      }

      const minY = Math.min(...yPositions);
      const maxY = Math.max(...yPositions);
      expect(minY).toBeLessThan(0); // Có nhấp nhô trọng tâm xuống
      expect(maxY).toBeCloseTo(0, 3); // Đỉnh nhịp chạm lại rest Y
    });

    it("áp tư thế xách gáy (dangle) đọc được từ chính diện: gối khép, cẳng chân đung đưa, tay buông sát người", () => {
      const anim = useAvatarAnimation();
      const { vrm, nodes } = makeVRM();

      anim.setState("dangle");
      advance(anim, vrm, 0.5);

      const leftUpperLeg = nodes.get("leftUpperLeg")!.rotation;
      const rightUpperLeg = nodes.get("rightUpperLeg")!.rotation;
      const leftLowerLeg = nodes.get("leftLowerLeg")!.rotation.x;
      const leftUpperArm = nodes.get("leftUpperArm")!.rotation.z;
      const rightUpperArm = nodes.get("rightUpperArm")!.rotation.z;
      const leftLowerArm = nodes.get("leftLowerArm")!.rotation.x;

      // Đùi chỉ hơi đưa ra trước, không co gối lên (nhìn chính diện không thấy được)
      expect(leftUpperLeg.x).toBeLessThan(0);
      expect(leftUpperLeg.x).toBeGreaterThan(-0.25);
      // Hai gối khép
      expect(Math.abs(leftUpperLeg.z)).toBeLessThanOrEqual(0.1);
      expect(Math.abs(rightUpperLeg.z)).toBeLessThanOrEqual(0.1);
      // Cẳng chân buông ra sau
      expect(leftLowerLeg).toBeGreaterThan(0.15);
      // Tay buông gần sát người (lúc đứng là ∓1,22), không dang ngang như ngôi sao (bản cũ ∓0,65)
      expect(leftUpperArm).toBeLessThan(-0.95);
      expect(rightUpperArm).toBeGreaterThan(0.95);
      // Cẳng tay hơi đưa ra trước
      expect(leftLowerArm).toBeLessThan(-0.3);
    });
  });

  describe("U33 — Blendspace 1D và đồng pha clip Mixamo walk/run", () => {
    /** Tạo clip tuần hoàn sin cho đùi trái với độ dịch pha tuỳ ý `phaseShiftCycles ∈ [0, 1)`. */
    function makePeriodicLegClip(name: string, duration: number, amplitude: number, phaseShiftCycles: number) {
      const steps = 32;
      const times: number[] = [];
      const values: number[] = [];
      for (let i = 0; i <= steps; i++) {
        const u = i / steps;
        times.push(u * duration);
        // Quy ước poseStride: leftUpperLeg.x = -sin(2π·(u - shift)) * amp -> cực tiểu tại u = (0.25 + shift) % 1
        const angle = -Math.sin(Math.PI * 2 * (u - phaseShiftCycles)) * amplitude;
        const half = angle / 2;
        values.push(Math.sin(half), 0, 0, Math.cos(half));
      }
      return {
        name,
        duration,
        tracks: {
          leftUpperLeg: { times, values },
        },
      };
    }

    it("computeBlendspaceWeights trộn liên tục idle ↔ walk ↔ run theo vận tốc thực", () => {
      const atZero = computeBlendspaceWeights(0);
      expect(atZero.walkWeight).toBe(0);
      expect(atZero.runWeight).toBe(0);

      const atHalfWalk = computeBlendspaceWeights(WALK_SPEED * 0.5);
      expect(atHalfWalk.walkWeight).toBeCloseTo(0.5, 4);
      expect(atHalfWalk.runWeight).toBe(0);

      const atWalk = computeBlendspaceWeights(WALK_SPEED);
      expect(atWalk.walkWeight).toBe(1);
      expect(atWalk.runWeight).toBe(0);
      expect(atWalk.effectiveStride).toBeCloseTo(STRIDE_LENGTH.walk, 6);

      const atMidRun = computeBlendspaceWeights((WALK_SPEED + RUN_SPEED) / 2);
      expect(atMidRun.walkWeight).toBe(1);
      expect(atMidRun.runWeight).toBeCloseTo(0.5, 4);
      expect(atMidRun.effectiveStride).toBeCloseTo((STRIDE_LENGTH.walk + STRIDE_LENGTH.run) / 2, 6);

      const atRun = computeBlendspaceWeights(RUN_SPEED);
      expect(atRun.walkWeight).toBe(1);
      expect(atRun.runWeight).toBe(1);
      expect(atRun.effectiveStride).toBeCloseTo(STRIDE_LENGTH.run, 6);
    });

    it("measureClipPhaseOffset đo đúng độ lệch pha khi clip walk (1.03s) và run (0.70s) bắt đầu ở hai pha khác nhau", () => {
      const walkClip = makePeriodicLegClip("walk", 1.03, 0.55, 0.0);
      const runClip = makePeriodicLegClip("run", 0.7, 0.72, 0.4);

      expect(measureClipPhaseOffset(walkClip)).toBeCloseTo(0, 1);
      expect(measureClipPhaseOffset(runClip)).toBeCloseTo(0.4, 1);
    });

    it("chuyển walk → run trên clip Mixamo khác chu kỳ giữ nguyên gaitPhase và không làm chân cắt kéo (đối chứng với blendspace: false)", () => {
      const walkClip = makePeriodicLegClip("walk", 1.03, 0.55, 0.0);
      // Clip run lệch pha 0.5 chu kỳ (đối pha 180°) và khác chu kỳ 0.70s so với walk 1.03s
      const runClip = makePeriodicLegClip("run", 0.7, 0.72, 0.5);

      const measureTransition = (blendspace: boolean) => {
        const anim = useAvatarAnimation({ blendspace });
        const { vrm, nodes } = makeVRM();
        anim.registerClip("walk", walkClip);
        anim.registerClip("run", runClip);

        const dt = 1 / 60;
        // Bước tới đúng đỉnh vung chân trái ra trước (gaitPhase ≈ 0.25 -> leftUpperLeg.x âm mạnh)
        for (let i = 0; i < 15; i++) {
          anim.updateLocomotionStep?.(WALK_SPEED * dt, WALK_SPEED, false, dt);
          anim.update(vrm, dt);
        }
        const angleBeforeSwitch = nodes.get("leftUpperLeg")!.rotation.x;
        const phaseBeforeSwitch = anim.getGaitPhase?.() ?? 0;

        // Tăng tốc sang RUN_SPEED: đo sai lệch pha so với sóng bước chuẩn `gaitPhase`
        let maxPhaseAngleError = 0;
        for (let i = 1; i <= 24; i++) {
          const speed = WALK_SPEED + ((RUN_SPEED - WALK_SPEED) * i) / 24;
          anim.updateLocomotionStep?.(speed * dt, speed, false, dt);
          anim.update(vrm, dt);
          const cur = nodes.get("leftUpperLeg")!.rotation.x;
          const phase = anim.getGaitPhase?.() ?? 0;
          const { runWeight } = computeBlendspaceWeights(speed);
          const expectedAmp = 0.55 + (0.72 - 0.55) * runWeight;
          const expectedAngle = -Math.sin(Math.PI * 2 * phase) * expectedAmp;
          maxPhaseAngleError = Math.max(maxPhaseAngleError, Math.abs(cur - expectedAngle));
        }
        const phaseAfterSwitch = anim.getGaitPhase?.() ?? 0;
        return {
          angleBeforeSwitch,
          maxPhaseAngleError,
          phaseBeforeSwitch,
          phaseAfterSwitch,
        };
      };

      const u33 = measureTransition(true);
      const legacy = measureTransition(false);

      // U33: đồng pha trên gaitPhase dùng chung -> bám sát sóng bước suốt quá trình chuyển walk -> run
      expect(u33.angleBeforeSwitch).toBeLessThan(-0.45);
      expect(u33.phaseBeforeSwitch).toBeGreaterThan(0.2);
      expect(u33.phaseAfterSwitch).not.toBe(0);
      expect(u33.maxPhaseAngleError).toBeLessThan(0.08);

      // Đối chứng âm: tắt blendspace khiến clip run (lệch pha 180° + reset stateTime về 0)
      // lệch pha nghiêm trọng khỏi chu kỳ bước thực tế (chân cắt kéo, > 5× U33)
      expect(legacy.maxPhaseAngleError).toBeGreaterThan(0.4);
    });
  });

  describe("U32 / D16 — retarget thân trên (spine/chest/upperChest/shoulder) và hipsPosition", () => {
    it("clip điều khiển chuỗi spine/chest/upperChest/shoulder và bật isUpperBodyDrivenByClip; không có clip thì giữ yên", () => {
      const angle = 0.42;
      const half = angle / 2;
      const anim = useAvatarAnimation();
      const { vrm, nodes } = makeVRM();

      // Khi chưa có clip (chế độ thủ tục): không đụng thân trên và cờ = false
      anim.setState("walk");
      advance(anim, vrm, 0.5);
      expect(anim.isUpperBodyDrivenByClip()).toBe(false);
      expect(nodes.has("spine")).toBe(false);
      expect(nodes.has("leftShoulder")).toBe(false);

      // Đăng ký clip có spine/chest/upperChest/leftShoulder/rightShoulder
      anim.registerClip("walk", {
        name: "mixamo-walk",
        duration: 1,
        tracks: {
          spine: { times: [0, 1], values: [Math.sin(half), 0, 0, Math.cos(half), Math.sin(half), 0, 0, Math.cos(half)] },
          chest: { times: [0, 1], values: [0, Math.sin(half), 0, Math.cos(half), 0, Math.sin(half), 0, Math.cos(half)] },
          upperChest: { times: [0, 1], values: [0, 0, Math.sin(half), Math.cos(half), 0, 0, Math.sin(half), Math.cos(half)] },
          leftShoulder: { times: [0, 1], values: [0, 0, Math.sin(half), Math.cos(half), 0, 0, Math.sin(half), Math.cos(half)] },
          rightShoulder: { times: [0, 1], values: [0, 0, -Math.sin(half), Math.cos(half), 0, 0, -Math.sin(half), Math.cos(half)] },
        },
      });
      advance(anim, vrm, 0.5);

      expect(anim.isUpperBodyDrivenByClip()).toBe(true);
      expect(nodes.get("spine")!.rotation.x).toBeCloseTo(angle, 2);
      expect(nodes.get("chest")!.rotation.y).toBeCloseTo(angle, 2);
      expect(nodes.get("upperChest")!.rotation.z).toBeCloseTo(angle, 2);
      expect(nodes.get("leftShoulder")!.rotation.z).toBeCloseTo(angle, 2);
      expect(nodes.get("rightShoulder")!.rotation.z).toBeCloseTo(-angle, 2);

      // Chuyển sang dangle (không có clip) và hết crossfade -> cờ trả về false
      anim.setState("dangle");
      advance(anim, vrm, 0.5);
      expect(anim.isUpperBodyDrivenByClip()).toBe(false);

      // Reset trả cờ về false
      anim.setState("walk");
      advance(anim, vrm, 0.5);
      expect(anim.isUpperBodyDrivenByClip()).toBe(true);
      anim.reset();
      expect(anim.isUpperBodyDrivenByClip()).toBe(false);
    });

    it("áp hipsPosition của clip lên rest position và bảo toàn khi applyFootPlant chạy ở walk/idle", () => {
      const scene = new THREE.Group();
      const hips = new THREE.Object3D();
      hips.position.set(0, 1.0, 0);
      const leftFoot = new THREE.Object3D();
      const rightFoot = new THREE.Object3D();
      leftFoot.position.set(-0.1, -1.0, 0);
      rightFoot.position.set(0.1, -0.92, 0);
      scene.add(hips);
      hips.add(leftFoot, rightFoot);
      const nodes = { hips, leftFoot, rightFoot };
      const vrm = {
        scene,
        humanoid: {
          normalizedRestPose: { hips: { position: [0, 1.0, 0] } },
          getNormalizedBoneNode: (bone: keyof typeof nodes) => nodes[bone] ?? null,
        },
      } as never;

      const anim = useAvatarAnimation();
      anim.registerClip("idle", {
        name: "idle-hips",
        duration: 1,
        tracks: { hips: { times: [0, 1], values: [0, 0, 0, 1, 0, 0, 0, 1] } },
        hipsPosition: { times: [0, 1], values: [0.04, -0.02, 0.01, 0.04, -0.02, 0.01] },
      });
      anim.registerClip("walk", {
        name: "walk-hips",
        duration: 1,
        tracks: { leftFoot: { times: [0, 1], values: [0, 0, 0, 1, 0, 0, 0, 1] } },
        hipsPosition: { times: [0, 1], values: [0.03, -0.05, 0.02, 0.03, -0.05, 0.02] },
      });

      // Idle: hipsPosition không bị applyFootPlant xoá về rest (0, 1.0, 0)
      anim.update(vrm, 1 / 60);
      expect(hips.position.x).toBeCloseTo(0.04, 4);
      expect(hips.position.y).toBeCloseTo(0.98, 4);
      expect(hips.position.z).toBeCloseTo(0.01, 4);

      // Walk với FootPlantIK bật: baseHipsPos = rest + walk offset vẫn được giữ nguyên trên X/Z
      anim.setState("walk");
      advance(anim, vrm, 0.5);
      expect(hips.position.x).toBeCloseTo(0.03, 4);
      expect(hips.position.z).toBeCloseTo(0.02, 4);
      expect(hips.position.y).toBeLessThan(0.99);
    });

    it("bỏ trục Y của hipsPosition khi state === 'jump' để tránh nhảy đúp với parabol locomotion", () => {
      const scene = new THREE.Group();
      const hips = new THREE.Object3D();
      hips.position.set(0, 1.0, 0);
      scene.add(hips);
      const vrm = {
        scene,
        humanoid: {
          normalizedRestPose: { hips: { position: [0, 1.0, 0] } },
          getNormalizedBoneNode: (bone: string) => (bone === "hips" ? hips : null),
        },
      } as never;

      const anim = useAvatarAnimation();
      anim.registerClip("jump", {
        name: "jump-hips",
        duration: 1,
        tracks: { hips: { times: [0, 1], values: [0, 0, 0, 1, 0, 0, 0, 1] } },
        hipsPosition: { times: [0, 1], values: [0.02, 0.55, -0.03, 0.02, 0.55, -0.03] },
      });

      anim.setState("jump");
      advance(anim, vrm, 0.5); // qua hết crossfade

      expect(hips.position.x).toBeCloseTo(0.02, 4);
      expect(hips.position.y).toBeCloseTo(1.0, 5); // trục Y bị bỏ hoàn toàn
      expect(hips.position.z).toBeCloseTo(-0.03, 4);
    });
  });

  describe("U33b / D39 — đồng bộ hipsPosition theo gaitPhase và trọng số blendspace", () => {
    /** Tạo clip tuần hoàn cho cả đùi trái lẫn hipsPosition.y với cùng độ dịch pha `phaseShiftCycles`. */
    function makePeriodicLegAndHipsClip(
      name: string,
      duration: number,
      legAmp: number,
      hipsAmp: number,
      phaseShiftCycles: number,
    ) {
      const steps = 32;
      const times: number[] = [];
      const rotValues: number[] = [];
      const hipsValues: number[] = [];
      for (let i = 0; i <= steps; i++) {
        const u = i / steps;
        times.push(u * duration);
        const wave = Math.sin(Math.PI * 2 * (u - phaseShiftCycles));
        const angle = -wave * legAmp;
        const half = angle / 2;
        rotValues.push(Math.sin(half), 0, 0, Math.cos(half));
        hipsValues.push(0, -wave * hipsAmp, 0);
      }
      return {
        name,
        duration,
        tracks: {
          leftUpperLeg: { times, values: rotValues },
        },
        hipsPosition: { times, values: hipsValues },
      };
    }

    it("đồng bộ hipsPosition theo gaitPhase suốt quá trình tăng tốc walk → run trên 2 clip lệch chu kỳ và lệch pha 180°, không nhảy bậc khi đổi state", () => {
      const globalFlags = globalThis as unknown as Record<string, unknown>;
      const prevFlag = globalFlags.LIVA_FOOT_PLANT;
      globalFlags.LIVA_FOOT_PLANT = false;

      try {
        const walkClip = makePeriodicLegAndHipsClip("walk", 1.03, 0.55, 0.04, 0.0);
        const runClip = makePeriodicLegAndHipsClip("run", 0.7, 0.72, 0.08, 0.5);

        const runRamp = (blendspace: boolean) => {
          const anim = useAvatarAnimation({ blendspace });
          const { vrm, nodes } = makeVRM();
          const hips = new THREE.Object3D();
          hips.position.set(0, 1.0, 0);
          nodes.set("hips", hips);
          anim.registerClip("walk", walkClip);
          anim.registerClip("run", runClip);

          const dt = 1 / 60;
          // Đi bộ 20 khung để stateTime != syncedTime rõ rệt trước khi tăng tốc sang chạy
          for (let i = 0; i < 20; i++) {
            anim.updateLocomotionStep?.(WALK_SPEED * dt, WALK_SPEED, false, dt);
            anim.update(vrm, dt);
          }

          let prevY = hips.position.y;
          let maxHipsError = 0;
          let maxFrameJumpY = 0;
          for (let i = 1; i <= 24; i++) {
            const speed = WALK_SPEED + ((RUN_SPEED - WALK_SPEED) * i) / 24;
            anim.updateLocomotionStep?.(speed * dt, speed, false, dt);
            anim.update(vrm, dt);

            const phase = anim.getGaitPhase?.() ?? 0;
            const { runWeight } = computeBlendspaceWeights(speed);
            const expectedAmp = 0.04 + (0.08 - 0.04) * runWeight;
            const expectedY = 1.0 - Math.sin(Math.PI * 2 * phase) * expectedAmp;

            maxHipsError = Math.max(maxHipsError, Math.abs(hips.position.y - expectedY));
            maxFrameJumpY = Math.max(maxFrameJumpY, Math.abs(hips.position.y - prevY));
            prevY = hips.position.y;
          }
          return { maxHipsError, maxFrameJumpY };
        };

        const synced = runRamp(true);
        const legacy = runRamp(false);

        // U33b: hipsPosition bám sát sóng pha bước chung + nội suy mượt theo runWeight, không nhảy bậc tại runWeight = 0.5
        expect(synced.maxHipsError).toBeLessThan(0.005);
        expect(synced.maxFrameJumpY).toBeLessThan(0.02);

        // Đối chứng với chế độ cũ không blendspace (lấy mẫu theo stateTime): lệch pha mạnh (> 10× U33b)
        expect(legacy.maxHipsError).toBeGreaterThan(0.04);
        expect(legacy.maxHipsError).toBeGreaterThan(synced.maxHipsError * 10);
      } finally {
        if (prevFlag === undefined) delete globalFlags.LIVA_FOOT_PLANT;
        else globalFlags.LIVA_FOOT_PLANT = prevFlag;
      }
    });

    it("nội suy tuyến tính hipsPosition theo đúng trọng số blendspace ở idle ↔ walk ↔ run và giữ rơi trục Y khi crossfade từ jump", () => {
      const globalFlags = globalThis as unknown as Record<string, unknown>;
      const prevFlag = globalFlags.LIVA_FOOT_PLANT;
      globalFlags.LIVA_FOOT_PLANT = false;

      try {
        const scene = new THREE.Group();
        const hips = new THREE.Object3D();
        hips.position.set(0, 1.0, 0);
        scene.add(hips);
        const vrm = {
          scene,
          humanoid: {
            normalizedRestPose: { hips: { position: [0, 1.0, 0] } },
            getNormalizedBoneNode: (bone: string) => (bone === "hips" ? hips : null),
          },
        } as never;

        const makeConstHipsClip = (name: string, offset: [number, number, number]) => ({
          name,
          duration: 1,
          tracks: { hips: { times: [0, 1], values: [0, 0, 0, 1, 0, 0, 0, 1] } },
          hipsPosition: { times: [0, 1], values: [...offset, ...offset] },
        });

        const anim = useAvatarAnimation({ blendspace: true });
        anim.registerClip("idle", makeConstHipsClip("idle", [0.02, -0.01, 0.0]));
        anim.registerClip("walk", makeConstHipsClip("walk", [0.06, -0.05, 0.04]));
        anim.registerClip("run", makeConstHipsClip("run", [0.1, -0.09, 0.08]));
        anim.registerClip("jump", makeConstHipsClip("jump", [0.0, 0.6, 0.0]));

        const dt = 1 / 60;

        // 1. Đứng yên (walkWeight = 0) -> đúng offset idle
        anim.updateLocomotionStep?.(0, 0, false, dt);
        anim.update(vrm, dt);
        expect(hips.position.x).toBeCloseTo(0.02, 4);
        expect(hips.position.y).toBeCloseTo(0.99, 4);
        expect(hips.position.z).toBeCloseTo(0.0, 4);

        // 2. Giữa idle và walk (walkWeight = 0.5) -> trung bình cộng idle và walk
        const halfWalk = WALK_SPEED * 0.5;
        anim.updateLocomotionStep?.(halfWalk * dt, halfWalk, false, dt);
        anim.update(vrm, dt);
        expect(hips.position.x).toBeCloseTo(0.04, 4);
        expect(hips.position.y).toBeCloseTo(0.97, 4);
        expect(hips.position.z).toBeCloseTo(0.02, 4);

        // 3. Giữa walk và run (runWeight = 0.5) -> trung bình cộng walk và run (không nhảy bậc)
        const midRun = (WALK_SPEED + RUN_SPEED) * 0.5;
        anim.updateLocomotionStep?.(midRun * dt, midRun, false, dt);
        anim.update(vrm, dt);
        expect(hips.position.x).toBeCloseTo(0.08, 4);
        expect(hips.position.y).toBeCloseTo(0.93, 4);
        expect(hips.position.z).toBeCloseTo(0.06, 4);

        // 4. Nhảy (airborne) -> bỏ trục Y của jump clip; hạ cánh sang walk -> crossfade mượt sang walk
        anim.updateLocomotionStep?.(0, 0, true, dt);
        advance(anim, vrm, 0.3);
        expect(hips.position.y).toBeCloseTo(1.0, 5);

        anim.updateLocomotionStep?.(WALK_SPEED * dt, WALK_SPEED, false, dt);
        anim.update(vrm, 0.01); // đầu crossfade jump -> walk: trung gian giữa 1.0 và 0.95
        expect(hips.position.y).toBeLessThan(1.0);
        expect(hips.position.y).toBeGreaterThan(0.95);
      } finally {
        if (prevFlag === undefined) delete globalFlags.LIVA_FOOT_PLANT;
        else globalFlags.LIVA_FOOT_PLANT = prevFlag;
      }
    });
  });

  describe("D56 H1 — hiệu chỉnh độ dài bước theo avatarScale và viewWidthWorld", () => {
    it("computeStrideScale trả 1 ở tham chiếu 0.45/16:9, tăng tuyến tính theo scale và nghịch đảo theo bề rộng khung nhìn", () => {
      expect(computeStrideScale(REFERENCE_AVATAR_SCALE, REFERENCE_VIEW_WIDTH)).toBeCloseTo(1, 6);
      expect(computeStrideScale(0.6, REFERENCE_VIEW_WIDTH)).toBeCloseTo(0.6 / 0.45, 6);
      expect(computeStrideScale(0.6, REFERENCE_VIEW_WIDTH * 2)).toBeCloseTo(0.6 / 0.9, 6);
      expect(computeStrideScale(0, REFERENCE_VIEW_WIDTH)).toBe(1);
      expect(computeStrideScale(0.6, 0)).toBe(1);
      expect(computeStrideScale(Number.NaN, REFERENCE_VIEW_WIDTH)).toBe(1);
      expect(computeStrideScale(100, REFERENCE_VIEW_WIDTH)).toBe(10);
      expect(computeStrideScale(0.001, REFERENCE_VIEW_WIDTH)).toBe(0.1);
    });

    it("setStrideScale(0.6) kéo dài effectiveStride 4/3 lần và làm gaitPhase tiến chậm lại đúng 3/4 lần cho cùng quãng đường", () => {
      const animRef = useAvatarAnimation();
      const animBig = useAvatarAnimation();
      animBig.setStrideScale?.(0.6, REFERENCE_VIEW_WIDTH);

      expect(animRef.getStrideScale?.()).toBeCloseTo(1, 6);
      expect(animBig.getStrideScale?.()).toBeCloseTo(4 / 3, 6);

      const dt = 1 / 120;
      const step = WALK_SPEED * dt;
      for (let i = 0; i < 30; i += 1) {
        animRef.updateLocomotionStep?.(step, WALK_SPEED, false, dt);
        animBig.updateLocomotionStep?.(step, WALK_SPEED, false, dt);
      }

      const wRef = animRef.getBlendspaceWeights!();
      const wBig = animBig.getBlendspaceWeights!();
      expect(wBig.effectiveStride / wRef.effectiveStride).toBeCloseTo(4 / 3, 5);
      expect(animBig.getGaitPhase!() / animRef.getGaitPhase!()).toBeCloseTo(0.75, 5);

      animBig.reset();
      expect(animBig.getStrideScale?.()).toBe(1);
    });
  });
});
