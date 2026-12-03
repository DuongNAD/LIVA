import { describe, expect, it } from "vitest";
import {
  CONTROLLED_BONES,
  MixamoRetargeter,
  mixamoBoneToVrm,
  sampleHipsPosition,
  sampleRetargetedClip,
  type QuaternionTuple,
  type RetargetBinding,
} from "../../src/composables/mixamoRetarget";

const axisAngle = (axis: "x" | "y" | "z", radians: number): QuaternionTuple => {
  const half = radians / 2;
  const sin = Math.sin(half);
  return [axis === "x" ? sin : 0, axis === "y" ? sin : 0, axis === "z" ? sin : 0, Math.cos(half)];
};

const identity: QuaternionTuple = [0, 0, 0, 1];

describe("MixamoRetargeter", () => {
  it("maps mixamorig names to limbs, hands, shoulders, spine chain and hips while keeping neck/head/fingers out", () => {
    expect(CONTROLLED_BONES).toHaveLength(18);
    expect(mixamoBoneToVrm("mixamorig:Hips")).toBe("hips");
    expect(mixamoBoneToVrm("mixamorig:Spine")).toBe("spine");
    expect(mixamoBoneToVrm("mixamorig:Spine1")).toBe("chest");
    expect(mixamoBoneToVrm("mixamorig:Spine2")).toBe("upperChest");
    expect(mixamoBoneToVrm("mixamorig:LeftShoulder")).toBe("leftShoulder");
    expect(mixamoBoneToVrm("mixamorig:RightShoulder")).toBe("rightShoulder");
    expect(mixamoBoneToVrm("mixamorigLeftUpLeg")).toBe("leftUpperLeg");
    expect(mixamoBoneToVrm("mixamorig:RightForeArm")).toBe("rightLowerArm");
    expect(mixamoBoneToVrm("mixamorig:LeftHand")).toBe("leftHand");
    expect(mixamoBoneToVrm("mixamorig:RightHand")).toBe("rightHand");
    expect(mixamoBoneToVrm("mixamorig:LeftHandIndex1")).toBeNull();
    expect(mixamoBoneToVrm("mixamorig:Neck")).toBeNull();
    expect(mixamoBoneToVrm("mixamorig:Head")).toBeNull();
  });

  it("converts the source quaternion delta through both source and target rest-pose axes", () => {
    const binding: RetargetBinding = {
      bone: "leftUpperArm",
      sourceRestLocal: identity,
      sourceRestWorld: axisAngle("z", Math.PI / 2),
      targetRestLocal: identity,
      targetRestWorld: identity,
    };
    const retargeter = new MixamoRetargeter([binding]);

    const actual = retargeter.retargetQuaternion("leftUpperArm", axisAngle("x", Math.PI / 2));
    const expected = axisAngle("y", Math.PI / 2);
    const alignment = Math.abs(actual.reduce((sum, value, index) => sum + value * expected[index], 0));

    expect(alignment).toBeCloseTo(1, 5);
  });

  it("retargets upper-body spine/shoulder tracks while dropping neck, head and unbound bones", () => {
    const retargeter = new MixamoRetargeter([
      {
        bone: "leftUpperArm",
        sourceRestLocal: identity,
        sourceRestWorld: identity,
        targetRestLocal: identity,
        targetRestWorld: identity,
      },
      {
        bone: "spine",
        sourceRestLocal: identity,
        sourceRestWorld: identity,
        targetRestLocal: identity,
        targetRestWorld: identity,
      },
    ]);

    const clip = retargeter.retargetClip({
      name: "mixamo-wave",
      duration: 1,
      tracks: [
        { name: "mixamorig:LeftArm.quaternion", times: [0, 1], values: [...identity, ...axisAngle("x", 1)] },
        { name: "mixamorig:Spine.quaternion", times: [0, 1], values: [...identity, ...axisAngle("y", 0.3)] },
        { name: "mixamorig:Spine2.quaternion", times: [0, 1], values: [...identity, ...identity] },
        { name: "mixamorig:Neck.quaternion", times: [0, 1], values: [...identity, ...identity] },
        { name: "mixamorig:Head.quaternion", times: [0, 1], values: [...identity, ...identity] },
      ],
    });

    expect(Object.keys(clip.tracks)).toEqual(["leftUpperArm", "spine"]);
    expect(clip.tracks.leftUpperArm?.times).toEqual([0, 1]);
    expect(clip.tracks.spine?.times).toEqual([0, 1]);
  });

  it("retargets and samples hipsPosition with hip-height scaling, VRM 0.x XZ sign inversion and clamping", () => {
    const binding: RetargetBinding = {
      bone: "hips",
      sourceRestLocal: identity,
      sourceRestWorld: identity,
      targetRestLocal: identity,
      targetRestWorld: identity,
    };
    const sourceClip = {
      name: "walk-hips",
      duration: 2,
      tracks: [
        { name: "mixamorig:Hips.quaternion", times: [0, 2], values: [...identity, ...identity] },
        {
          name: "mixamorig:Hips.position",
          times: [0, 1, 2],
          values: [
            0, 200, 0,
            20, 180, 10,
            0, 200, 0,
          ],
        },
      ],
    };

    const vrm1Clip = new MixamoRetargeter([binding], {
      sourceRestPosition: [0, 200, 0],
      scale: 0.005, // target restY=1.0 / source restY=200
      xzSign: 1,
    }).retargetClip(sourceClip);

    expect(vrm1Clip.hipsPosition?.times).toEqual([0, 1, 2]);
    expect(sampleHipsPosition(vrm1Clip, 1, false)).toEqual([0.1, -0.1, 0.05]);
    expect(sampleHipsPosition(vrm1Clip, 0.5, false)).toEqual([0.05, -0.05, 0.025]);
    expect(sampleHipsPosition(vrm1Clip, -3, false)).toEqual([0, 0, 0]);
    expect(sampleHipsPosition(vrm1Clip, 10, false)).toEqual([0, 0, 0]);
    expect(sampleHipsPosition(vrm1Clip, 3, true)).toEqual([0.1, -0.1, 0.05]);

    const vrm0Clip = new MixamoRetargeter([binding], {
      sourceRestPosition: [0, 200, 0],
      scale: 0.005,
      xzSign: -1,
    }).retargetClip(sourceClip);
    expect(sampleHipsPosition(vrm0Clip, 1, false)).toEqual([-0.1, -0.1, -0.05]);

    const noHipsPosClip = new MixamoRetargeter([binding]).retargetClip(sourceClip);
    expect(noHipsPosClip.hipsPosition).toBeUndefined();
    expect(sampleHipsPosition(noHipsPosClip, 0.5, true)).toBeNull();
  });

  it("samples quaternion keyframes with spherical interpolation and looping", () => {
    const halfway = sampleRetargetedClip({
      name: "walk",
      duration: 1,
      tracks: {
        leftUpperLeg: {
          times: [0, 1],
          values: [...identity, ...axisAngle("x", Math.PI)],
        },
      },
    }, 0.5, true);
    const looped = sampleRetargetedClip({
      name: "walk",
      duration: 1,
      tracks: {
        leftUpperLeg: {
          times: [0, 1],
          values: [...identity, ...axisAngle("x", Math.PI)],
        },
      },
    }, 1.5, true);

    expect(halfway.leftUpperLeg?.[0]).toBeCloseTo(Math.PI / 2, 4);
    expect(looped.leftUpperLeg?.[0]).toBeCloseTo(Math.PI / 2, 4);
  });

  // ── U31(c): tìm khung khoá bằng nhị phân thay vì quét tuyến tính ──────────
  // `sampleTrack` cũ dùng `Array.findIndex`, quét từ đầu cho MỖI xương MỖI
  // khung hình. Đổi sang tìm nhị phân phải giữ **nguyên** ngữ nghĩa ở cả bốn
  // biên dưới đây — đây là chỗ dễ lệch một đơn vị nhất.
  describe("tìm khung khoá — biên phải giữ nguyên ngữ nghĩa cũ", () => {
    /** Clip 5 khung khoá, quay quanh trục x từ 0 tới π theo bốn chặng đều. */
    const clip = {
      name: "walk",
      duration: 4,
      tracks: {
        leftUpperLeg: {
          times: [0, 1, 2, 3, 4],
          values: [
            ...axisAngle("x", 0),
            ...axisAngle("x", Math.PI / 4),
            ...axisAngle("x", Math.PI / 2),
            ...axisAngle("x", (3 * Math.PI) / 4),
            ...axisAngle("x", Math.PI),
          ],
        },
      },
    };
    const goc = (time: number) => sampleRetargetedClip(clip, time, false).leftUpperLeg?.[0];

    it("trước khung khoá đầu ⇒ kẹp về khung đầu", () => {
      expect(goc(-5)).toBeCloseTo(0, 4);
    });

    it("sau khung khoá cuối ⇒ kẹp về khung cuối", () => {
      // Không lặp nên thời gian bị kẹp về `duration`; giá trị là khung cuối.
      expect(goc(99)).toBeCloseTo(Math.PI, 4);
    });

    it("trúng đúng một khung khoá ⇒ trả chính giá trị đó", () => {
      expect(goc(0)).toBeCloseTo(0, 4);
      expect(goc(1)).toBeCloseTo(Math.PI / 4, 4);
      expect(goc(2)).toBeCloseTo(Math.PI / 2, 4);
      expect(goc(4)).toBeCloseTo(Math.PI, 4);
    });

    it("nội suy đúng ở giữa MỌI cặp khung khoá, không chỉ cặp đầu", () => {
      // Đây là ca mà một lỗi lệch-một-đơn vị trong tìm nhị phân sẽ lộ ra: cặp
      // đầu vẫn đúng nhờ may, các cặp sau thì không.
      expect(goc(0.5)).toBeCloseTo(Math.PI / 8, 4);
      expect(goc(1.5)).toBeCloseTo((3 * Math.PI) / 8, 4);
      expect(goc(2.5)).toBeCloseTo((5 * Math.PI) / 8, 4);
      expect(goc(3.5)).toBeCloseTo((7 * Math.PI) / 8, 4);
    });

    it("track một khung khoá duy nhất không làm hỏng phép tìm", () => {
      const motKhung = sampleRetargetedClip({
        name: "idle",
        duration: 0,
        tracks: { leftUpperLeg: { times: [0], values: [...axisAngle("x", Math.PI / 3)] } },
      }, 12.5, true);
      expect(motKhung.leftUpperLeg?.[0]).toBeCloseTo(Math.PI / 3, 4);
    });
  });
});
