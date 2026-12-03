import { describe, expect, it } from "vitest";
import * as THREE from "three";
import { retargetMixamoClip } from "../../src/composables/mixamoClipLoader";

describe("retargetMixamoClip", () => {
  it("builds rest-pose bindings from the loaded Mixamo rig and normalized VRM bones", () => {
    const sourceRoot = new THREE.Group();
    const sourceArm = new THREE.Object3D();
    sourceArm.name = "mixamorig:LeftArm";
    sourceRoot.add(sourceArm);

    const targetArm = new THREE.Object3D();
    targetArm.name = "VRMNormalizedLeftUpperArm";
    const targetScene = new THREE.Group();
    targetScene.add(targetArm);

    const clip = retargetMixamoClip(sourceRoot, {
      name: "wave",
      duration: 1,
      tracks: [{
        name: "mixamorig:LeftArm.quaternion",
        times: [0, 1],
        values: [0, 0, 0, 1, Math.sin(0.5), 0, 0, Math.cos(0.5)],
      }],
    }, {
      scene: targetScene,
      humanoid: {
        getNormalizedBoneNode: (bone: string) => bone === "leftUpperArm" ? targetArm : null,
      },
    } as never);

    expect(Object.keys(clip.tracks)).toEqual(["leftUpperArm"]);
    expect(clip.tracks.leftUpperArm?.values).toHaveLength(8);
  });

  it("gives the same tracks whatever pose and placement the avatar has when the clips load", () => {
    // In the worker the avatar is already playing the procedural idle (arms down) under a possibly turned
    // avatarRoot when the clips load; the clip must still be retargeted against the rest pose.
    const build = (parentTurn: number, parentScale: number, armDown = 0) => {
      const sourceRoot = new THREE.Group();
      const sourceArm = new THREE.Object3D();
      sourceArm.name = "mixamorig:LeftArm";
      sourceArm.quaternion.setFromAxisAngle(new THREE.Vector3(0, 0, 1), -0.4);
      sourceRoot.add(sourceArm);
      const targetArm = new THREE.Object3D();
      targetArm.quaternion.setFromAxisAngle(new THREE.Vector3(0, 0, 1), -armDown);
      const targetScene = new THREE.Group();
      targetScene.add(targetArm);
      const avatarRoot = new THREE.Group();
      avatarRoot.rotation.set(0.05, parentTurn, 0.08);
      avatarRoot.scale.setScalar(parentScale);
      avatarRoot.add(targetScene);
      avatarRoot.updateMatrixWorld(true);
      return retargetMixamoClip(sourceRoot, {
        name: "idle",
        duration: 1,
        tracks: [{
          name: "mixamorig:LeftArm.quaternion",
          times: [0, 1],
          values: [0, 0, Math.sin(-0.6), Math.cos(-0.6), Math.sin(0.3), 0, Math.sin(-0.6), Math.cos(-0.6)],
        }],
      }, {
        scene: targetScene,
        humanoid: { getNormalizedBoneNode: (bone: string) => bone === "leftUpperArm" ? targetArm : null },
      } as never).tracks.leftUpperArm!.values;
    };
    const facingFront = build(0, 1);
    for (const [turn, scale, armDown] of [[0.5, 1, 0], [Math.PI, 1, 0], [-1.2, 0.6, 0], [0, 1, 1.2], [0.4, 0.45, 1.2]]) {
      const turned = build(turn, scale, armDown);
      turned.forEach((value, index) => expect(value).toBeCloseTo(facingFront[index], 5));
    }
  });

  it("fails clearly when an FBX clip has no usable mapped quaternion tracks", () => {
    const sourceRoot = new THREE.Group();
    const targetScene = new THREE.Group();

    expect(() => retargetMixamoClip(sourceRoot, {
      name: "camera-only",
      duration: 1,
      tracks: [{ name: "Camera.position", times: [0], values: [0, 0, 0] }],
    }, {
      scene: targetScene,
      humanoid: { getNormalizedBoneNode: () => null },
    } as never)).toThrow("no mapped humanoid quaternion tracks");
  });
});
