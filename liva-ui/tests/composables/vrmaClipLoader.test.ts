import fs from "node:fs";
import path from "node:path";
import { describe, expect, it, vi } from "vitest";
import * as THREE from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { FBXLoader } from "three/examples/jsm/loaders/FBXLoader.js";
import type { VRM } from "@pixiv/three-vrm";
import {
  VRMAnimation,
  VRMLookAtQuaternionProxy,
} from "@pixiv/three-vrm-animation";
import {
  CONTROLLED_BONES,
  sampleRetargetedClip,
} from "../../src/composables/mixamoRetarget";
import {
  loadAvatarClip,
  loadMixamoAnimationSet,
} from "../../src/composables/mixamoClipLoader";
import {
  ensureVrmLookAtQuaternionProxy,
  extractVrmaRetargetedClip,
  isVrmaPath,
  loadVrmaClip,
  parseVrmaBuffer,
  vrmAnimationClipToRetargetedClip,
} from "../../src/composables/vrmaClipLoader";

function createSyntheticVrm(
  metaVersion: "0" | "1" = "1",
  withLookAt = true,
  bonesToMap: readonly string[] = CONTROLLED_BONES,
): VRM {
  const scene = new THREE.Group();
  const boneMap = new Map<string, THREE.Object3D>();
  for (const bone of bonesToMap) {
    const node = new THREE.Object3D();
    node.name = `J_Bip_${bone}`;
    scene.add(node);
    boneMap.set(bone, node);
  }
  return {
    scene,
    meta: { metaVersion },
    humanoid: {
      getNormalizedBoneNode: (bone: string) => boneMap.get(bone) ?? null,
      normalizedRestPose: {
        hips: {
          position: [0, 0.9, 0],
        },
      },
    },
    lookAt: withLookAt ? ({ yaw: 0, pitch: 0 } as never) : undefined,
  } as unknown as VRM;
}

describe("vrmaClipLoader", () => {
  it("detects .vrma paths case-insensitively and ignores query/hash", () => {
    expect(isVrmaPath("/animations/vrma/wave.vrma")).toBe(true);
    expect(isVrmaPath("/animations/vrma/WAVE.VRMA?v=2#clip")).toBe(true);
    expect(isVrmaPath("/animations/mixamo/wave.fbx")).toBe(false);
    expect(isVrmaPath("/animations/vrma/wave.fbx")).toBe(false);
    expect(isVrmaPath("")).toBe(false);
  });

  it("adds VRMLookAtQuaternionProxy once when lookAt exists and keeps its standard name", () => {
    const vrmNoLookAt = createSyntheticVrm("1", false);
    expect(ensureVrmLookAtQuaternionProxy(vrmNoLookAt)).toBeNull();

    const vrm = createSyntheticVrm("1", true);
    const first = ensureVrmLookAtQuaternionProxy(vrm);
    expect(first).toBeInstanceOf(VRMLookAtQuaternionProxy);
    expect(first?.name).toBe("VRMLookAtQuaternionProxy");

    first!.name = "";
    const second = ensureVrmLookAtQuaternionProxy(vrm);
    expect(second).toBe(first);
    expect(second?.name).toBe("VRMLookAtQuaternionProxy");
    expect(
      vrm.scene.children.filter((c) => c instanceof VRMLookAtQuaternionProxy),
    ).toHaveLength(1);
  });

  it("converts a synthetic THREE.AnimationClip keeping only CONTROLLED_BONES quaternion tracks", () => {
    const vrm = createSyntheticVrm("1", false, [...CONTROLLED_BONES, "head", "neck"]);
    const syntheticClip = new THREE.AnimationClip("synth_wave", 2.0, [
      new THREE.QuaternionKeyframeTrack(
        "J_Bip_leftUpperArm.quaternion",
        [0, 1],
        [0, 0, 0, 1, 0, 0.5, 0, 0.8660254],
      ),
      new THREE.VectorKeyframeTrack("J_Bip_hips.position", [0, 1], [0, 0.9, 0, 0, 1.0, 0]),
      new THREE.QuaternionKeyframeTrack("J_Bip_head.quaternion", [0], [0, 0.2, 0, 0.98]),
      new THREE.QuaternionKeyframeTrack("J_Bip_neck.quaternion", [0], [0, 0, 0, 1]),
      new THREE.QuaternionKeyframeTrack("J_Bip_spine.quaternion", [0], [0, 0, 0, 1]),
    ]);

    const retargeted = vrmAnimationClipToRetargetedClip(syntheticClip, vrm);
    expect(retargeted.name).toBe("synth_wave");
    expect(retargeted.duration).toBe(2.0);
    expect(Object.keys(retargeted.tracks)).toEqual(["leftUpperArm", "spine"]);
    expect(retargeted.tracks.leftUpperArm?.times).toEqual([0, 1]);

    const headOnlyClip = new THREE.AnimationClip("head_only", 1.0, [
      new THREE.QuaternionKeyframeTrack("J_Bip_head.quaternion", [0], [0, 0, 0, 1]),
    ]);
    expect(() => vrmAnimationClipToRetargetedClip(headOnlyClip, vrm)).toThrow(
      /no mapped controlled humanoid quaternion tracks/i,
    );
  });

  it("extracts VRMAnimation via createVRMAnimationClip with zero lookAt warnings and VRM 0.x flip", () => {
    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});
    try {
      const vrmAnimation = new VRMAnimation();
      vrmAnimation.duration = 1.5;
      vrmAnimation.humanoidTracks.rotation.set(
        "leftUpperArm",
        new THREE.QuaternionKeyframeTrack(
          "leftUpperArm.quaternion",
          [0, 1.5],
          [0.1, 0.2, 0.3, 0.9, -0.1, 0.2, -0.3, 0.9],
        ),
      );
      vrmAnimation.humanoidTracks.rotation.set(
        "head",
        new THREE.QuaternionKeyframeTrack(
          "head.quaternion",
          [0, 1.5],
          [0, 0.1, 0, 0.99, 0, 0, 0, 1],
        ),
      );
      vrmAnimation.humanoidTracks.rotation.set(
        "neck",
        new THREE.QuaternionKeyframeTrack("neck.quaternion", [0], [0, 0, 0, 1]),
      );
      vrmAnimation.humanoidTracks.rotation.set(
        "spine",
        new THREE.QuaternionKeyframeTrack("spine.quaternion", [0], [0, 0, 0, 1]),
      );

      const vrm1 = createSyntheticVrm("1", true, [...CONTROLLED_BONES, "head", "neck"]);
      const clip1 = extractVrmaRetargetedClip(vrmAnimation, vrm1, "custom");
      expect(warnSpy).not.toHaveBeenCalled();
      expect(clip1.name).toBe("custom");
      expect(clip1.duration).toBe(1.5);
      expect(Object.keys(clip1.tracks)).toEqual(["leftUpperArm", "spine"]);
      expect(clip1.tracks.leftUpperArm?.values.slice(0, 4)).toEqual(
        [0.1, 0.2, 0.3, 0.9].map(Math.fround),
      );

      const vrm0 = createSyntheticVrm("0", true, [...CONTROLLED_BONES, "head"]);
      const clip0 = extractVrmaRetargetedClip(vrmAnimation, vrm0, "v0");
      expect(warnSpy).not.toHaveBeenCalled();
      // VRM 0.x negates x and z (even indices 0 and 2) while preserving y and w
      expect(clip0.tracks.leftUpperArm?.values.slice(0, 4)).toEqual(
        [-0.1, 0.2, -0.3, 0.9].map(Math.fround),
      );

      const emptyAnim = new VRMAnimation();
      emptyAnim.duration = 1.0;
      emptyAnim.humanoidTracks.rotation.set(
        "head",
        new THREE.QuaternionKeyframeTrack("head.quaternion", [0], [0, 0, 0, 1]),
      );
      expect(() => extractVrmaRetargetedClip(emptyAnim, vrm1, "head_only")).toThrow(
        /no mapped controlled humanoid quaternion tracks/i,
      );
    } finally {
      warnSpy.mockRestore();
    }
  });

  it("parses real wave.vrma buffer into controlled tracks without leaking head/neck", async () => {
    const wavePath = path.resolve(
      __dirname,
      "../../public/animations/vrma/wave.vrma",
    );
    const bytes = fs.readFileSync(wavePath);
    const buffer = bytes.buffer.slice(
      bytes.byteOffset,
      bytes.byteOffset + bytes.byteLength,
    );
    const vrm = createSyntheticVrm("1", true, [
      ...CONTROLLED_BONES,
      "neck",
      "head",
    ]);

    const clip = await parseVrmaBuffer(buffer, vrm, "/animations/vrma/wave.vrma");
    expect(clip.name).toBe("wave");
    expect(clip.duration).toBeGreaterThan(0);
    expect(Object.keys(clip.tracks)).toContain("rightUpperArm");
    expect(Object.keys(clip.tracks)).toContain("spine");
    expect(Object.keys(clip.tracks)).not.toContain("head");
    expect(Object.keys(clip.tracks)).not.toContain("neck");
    expect(
      vrm.scene.children.some((c) => c instanceof VRMLookAtQuaternionProxy),
    ).toBe(true);

    const pose = sampleRetargetedClip(clip, clip.duration * 0.5, false);
    expect(pose.rightUpperArm).toBeDefined();
    expect(pose.rightUpperArm?.every((n) => Number.isFinite(n))).toBe(true);
  });

  it("rejects invalid buffers and glTF scenes without VRMAnimation", async () => {
    const vrm = createSyntheticVrm("1", false);
    const bad = new Uint8Array([1, 2, 3, 4]).buffer;
    await expect(parseVrmaBuffer(bad, vrm, "broken.vrma")).rejects.toThrow();

    const parseSpy = vi
      .spyOn(GLTFLoader.prototype, "parse")
      .mockImplementationOnce((_buf, _path, onLoad) => {
        onLoad({ userData: {}, animations: [] } as never);
      });
    await expect(parseVrmaBuffer(new ArrayBuffer(8), vrm, "empty.vrma")).rejects.toThrow(
      /does not contain a VRMAnimation/i,
    );
    parseSpy.mockRestore();
  });

  it("dispatches .vrma via GLTFLoader and .fbx via FBXLoader in loadMixamoAnimationSet", async () => {
    const vrmAnim = new VRMAnimation();
    vrmAnim.duration = 2;
    vrmAnim.humanoidTracks.rotation.set(
      "leftUpperArm",
      new THREE.QuaternionKeyframeTrack("leftUpperArm.quaternion", [0], [0, 0, 0, 1]),
    );
    const gltfSpy = vi
      .spyOn(GLTFLoader.prototype, "load")
      .mockImplementationOnce((_url, onLoad) => {
        onLoad({ userData: { vrmAnimations: [vrmAnim] }, animations: [] } as never);
      });

    const sourceRoot = new THREE.Group();
    const fbxArm = new THREE.Object3D();
    fbxArm.name = "mixamorig:LeftArm";
    sourceRoot.add(fbxArm);
    sourceRoot.animations = [
      {
        name: "idle_fbx",
        duration: 1,
        tracks: [
          {
            name: "mixamorig:LeftArm.quaternion",
            times: [0],
            values: [0, 0, 0, 1],
          },
        ],
      },
    ];
    const fbxSpy = vi
      .spyOn(FBXLoader.prototype, "load")
      .mockImplementationOnce((_url, onLoad) => {
        onLoad(sourceRoot);
      });

    const vrm = createSyntheticVrm("1", true);
    const { clips, failures } = await loadMixamoAnimationSet(vrm, {
      wave: "/animations/vrma/wave.vrma",
      idle: "/animations/mixamo/idle.fbx",
    });

    expect(failures).toEqual({});
    expect(clips.wave?.duration).toBe(2);
    expect(clips.idle?.name).toBe("idle_fbx");
    expect(gltfSpy).toHaveBeenCalledWith(
      "/animations/vrma/wave.vrma",
      expect.any(Function),
      undefined,
      expect.any(Function),
    );
    expect(fbxSpy).toHaveBeenCalledWith(
      "/animations/mixamo/idle.fbx",
      expect.any(Function),
      undefined,
      expect.any(Function),
    );

    const directSpy = vi
      .spyOn(GLTFLoader.prototype, "load")
      .mockImplementation((_url, onLoad) => {
        onLoad({ userData: {}, animations: [] } as never);
      });
    await expect(loadVrmaClip("/animations/vrma/missing.vrma", vrm)).rejects.toThrow(
      /does not contain a VRMAnimation/i,
    );
    await expect(loadAvatarClip("/animations/vrma/missing.vrma", vrm)).rejects.toThrow(
      /does not contain a VRMAnimation/i,
    );

    directSpy.mockRestore();
    gltfSpy.mockRestore();
    fbxSpy.mockRestore();
  });
});
