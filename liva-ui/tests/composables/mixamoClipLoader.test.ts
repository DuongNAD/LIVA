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

  it("retargets upper-body bones and hipsPosition invariantly across avatarRoot transform, live hips offset and VRM 0.x/1.0", () => {
    const build = (
      metaVersion: "0" | "1",
      parentTurn: number,
      parentScale: number,
      liveHipsOffsetY: number,
      includeUpperChest: boolean,
    ) => {
      const sourceRoot = new THREE.Group();
      const sourceHips = new THREE.Object3D();
      sourceHips.name = "mixamorig:Hips";
      sourceHips.position.set(0, 200, 0);
      const sourceSpine = new THREE.Object3D();
      sourceSpine.name = "mixamorig:Spine";
      const sourceChest = new THREE.Object3D();
      sourceChest.name = "mixamorig:Spine1";
      const sourceUpperChest = new THREE.Object3D();
      sourceUpperChest.name = "mixamorig:Spine2";
      const sourceShoulder = new THREE.Object3D();
      sourceShoulder.name = "mixamorig:LeftShoulder";
      sourceRoot.add(sourceHips, sourceSpine, sourceChest, sourceUpperChest, sourceShoulder);

      const targetNodes: Record<string, THREE.Object3D> = {
        hips: new THREE.Object3D(),
        spine: new THREE.Object3D(),
        chest: new THREE.Object3D(),
        leftShoulder: new THREE.Object3D(),
      };
      if (includeUpperChest) targetNodes.upperChest = new THREE.Object3D();
      targetNodes.hips.position.set(0, 1.0 + liveHipsOffsetY, 0);
      targetNodes.spine.rotation.set(0.3, -0.2, 0.1);

      const targetScene = new THREE.Group();
      Object.values(targetNodes).forEach((n) => targetScene.add(n));
      const avatarRoot = new THREE.Group();
      avatarRoot.rotation.set(0.1, parentTurn, -0.05);
      avatarRoot.scale.setScalar(parentScale);
      avatarRoot.add(targetScene);
      avatarRoot.updateMatrixWorld(true);

      return retargetMixamoClip(
        sourceRoot,
        {
          name: "upper-body",
          duration: 1,
          tracks: [
            { name: "mixamorig:Hips.quaternion", times: [0, 1], values: [0, 0, 0, 1, 0, 0, 0, 1] },
            { name: "mixamorig:Hips.position", times: [0, 1], values: [0, 200, 0, 20, 180, 10] },
            { name: "mixamorig:Spine.quaternion", times: [0, 1], values: [0, 0, 0, 1, Math.sin(0.2), 0, 0, Math.cos(0.2)] },
            { name: "mixamorig:Spine1.quaternion", times: [0, 1], values: [0, 0, 0, 1, 0, Math.sin(0.15), 0, Math.cos(0.15)] },
            { name: "mixamorig:Spine2.quaternion", times: [0, 1], values: [0, 0, 0, 1, 0, 0, Math.sin(0.1), Math.cos(0.1)] },
            { name: "mixamorig:LeftShoulder.quaternion", times: [0, 1], values: [0, 0, 0, 1, 0, 0, Math.sin(0.25), Math.cos(0.25)] },
          ],
        },
        {
          scene: targetScene,
          meta: { metaVersion },
          humanoid: {
            normalizedRestPose: { hips: { position: [0, 1.0, 0] } },
            getNormalizedBoneNode: (bone: string) => targetNodes[bone] ?? null,
          },
        } as never,
      );
    };

    const baselineV1 = build("1", 0, 1, 0, true);
    const transformedV1 = build("1", Math.PI * 0.75, 0.55, 0.35, true);
    expect(Object.keys(baselineV1.tracks).sort()).toEqual(["chest", "hips", "leftShoulder", "spine", "upperChest"]);
    expect(baselineV1.hipsPosition?.values).toEqual([0, 0, 0, 0.1, -0.1, 0.05]);
    expect(transformedV1.hipsPosition?.values).toEqual(baselineV1.hipsPosition?.values);
    expect(transformedV1.tracks.spine?.values).toEqual(baselineV1.tracks.spine?.values);
    expect(transformedV1.tracks.leftShoulder?.values).toEqual(baselineV1.tracks.leftShoulder?.values);

    // VRM without optional upperChest skips upperChest cleanly
    const noUpperChest = build("1", 0, 1, 0, false);
    expect(noUpperChest.tracks.upperChest).toBeUndefined();
    expect(noUpperChest.tracks.chest).toBeDefined();

    // VRM 0.x negates X and Z offsets (matching VRMUtils.rotateVRM0 + VRMHumanoidRig.update)
    const vrm0 = build("0", 0, 1, 0, true);
    expect(vrm0.hipsPosition?.values).toEqual([-0, 0, -0, -0.1, -0.1, -0.05]);
  });
});
