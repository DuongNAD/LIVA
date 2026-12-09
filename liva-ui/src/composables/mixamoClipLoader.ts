import * as THREE from "three";
import { FBXLoader } from "three/examples/jsm/loaders/FBXLoader.js";
import type { VRM } from "@pixiv/three-vrm";
import {
  MixamoRetargeter,
  mixamoBoneToVrm,
  type HipsPositionBinding,
  type QuaternionTuple,
  type RetargetBinding,
  type RetargetedClip,
  type SourceAnimationClip,
} from "./mixamoRetarget";
import type { AvatarClipState, ControlledBone } from "./useAvatarAnimation";
import { isVrmaPath, loadVrmaClip } from "./vrmaClipLoader";

/**
 * Bộ clip nạp mặc định cho cả cốc lẫn desktop.
 *
 * Không có `idle`: trạng thái đứng yên dùng tư thế công thức `poseIdle()` trong
 * `useAvatarAnimation.ts` (hai chân khép, tay buông, thở nhẹ). Clip Mixamo `idle.fbx` cũ là
 * dáng đứng chung, hai chân dạng ngang vai. Chủ dự án xem cả hai trên Pi 5 thật ngày 09/12/2026
 * và chọn tư thế công thức, áp cho cả desktop (`test_runs/lead_PI_K74_0912.md`).
 * Muốn nạp lại một clip đứng yên thì truyền `paths` có khoá `idle` cho `loadMixamoAnimationSet`.
 */
export const DEFAULT_MIXAMO_CLIP_PATHS: Partial<Record<AvatarClipState, string>> = {
  walk: "/animations/mixamo/walk.fbx",
  run: "/animations/mixamo/run.fbx",
  jump: "/animations/mixamo/jump.fbx",
  wave: "/animations/mixamo/wave.fbx",
  thinking: "/animations/mixamo/thinking.fbx",
};

const toTuple = (value: THREE.Quaternion): QuaternionTuple => [value.x, value.y, value.z, value.w];
const NORMALIZED_REST: QuaternionTuple = [0, 0, 0, 1];

export function retargetMixamoClip(
  sourceRoot: THREE.Object3D,
  sourceClip: SourceAnimationClip,
  targetVrm: VRM,
): RetargetedClip {
  sourceRoot.updateMatrixWorld(true);

  const sourceNodes = new Map<ControlledBone, THREE.Object3D>();
  sourceRoot.traverse((node) => {
    const bone = mixamoBoneToVrm(node.name);
    if (bone && !sourceNodes.has(bone)) sourceNodes.set(bone, node);
  });

  // Target rest = identity. A normalized humanoid bone (three-vrm) has an identity rest rotation, relative
  // to the VRM root, by definition. Reading the live nodes instead took whatever pose they held when the
  // clips loaded: the avatar worker is already playing the procedural idle by then, so the clip's arm-down
  // was added on top of an arm that was already down (upper arm at 141 deg instead of 75), and a turned
  // `avatarRoot` leaked in as well. Arms went through the torso and the sleeves smeared into flat slabs, on
  // every model.
  const bindings: RetargetBinding[] = [];
  for (const [bone, sourceNode] of sourceNodes) {
    if (!targetVrm.humanoid.getNormalizedBoneNode(bone)) continue;
    const sourceWorld = sourceNode.getWorldQuaternion(new THREE.Quaternion());
    bindings.push({
      bone,
      sourceRestLocal: toTuple(sourceNode.quaternion),
      sourceRestWorld: toTuple(sourceWorld),
      targetRestLocal: NORMALIZED_REST,
      targetRestWorld: NORMALIZED_REST,
    });
  }

  let hipsPositionBinding: HipsPositionBinding | undefined;
  const sourceHips = sourceNodes.get("hips");
  const targetHips = targetVrm.humanoid.getNormalizedBoneNode("hips");
  if (sourceHips && targetHips) {
    const humanoidWithRest = targetVrm.humanoid as unknown as {
      normalizedRestPose?: { hips?: { position?: readonly number[] } };
    };
    const restPoseY = humanoidWithRest.normalizedRestPose?.hips?.position?.[1];
    const targetHipsRestY = typeof restPoseY === "number" && Number.isFinite(restPoseY)
      ? restPoseY
      : targetHips.position.y;
    const sourceHipsRestY = sourceHips.position.y;
    if (
      Number.isFinite(sourceHipsRestY) &&
      sourceHipsRestY > 1e-4 &&
      Number.isFinite(targetHipsRestY) &&
      targetHipsRestY > 1e-4
    ) {
      const metaVersion = (targetVrm as unknown as { meta?: { metaVersion?: string } }).meta?.metaVersion;
      hipsPositionBinding = {
        sourceRestPosition: [sourceHips.position.x, sourceHips.position.y, sourceHips.position.z],
        scale: targetHipsRestY / sourceHipsRestY,
        xzSign: metaVersion === "0" ? -1 : 1,
      };
    }
  }

  const clip = new MixamoRetargeter(bindings, hipsPositionBinding).retargetClip(sourceClip);
  if (Object.keys(clip.tracks).length === 0) {
    throw new Error(`Mixamo clip "${sourceClip.name}" has no mapped humanoid quaternion tracks`);
  }
  return clip;
}

export function loadMixamoClip(path: string, targetVrm: VRM): Promise<RetargetedClip> {
  const loader = new FBXLoader();
  return new Promise((resolve, reject) => {
    loader.load(
      path,
      (sourceRoot) => {
        const sourceClip = sourceRoot.animations[0] as SourceAnimationClip | undefined;
        if (!sourceClip) {
          reject(new Error(`Mixamo FBX "${path}" does not contain an animation clip`));
          return;
        }
        try {
          resolve(retargetMixamoClip(sourceRoot, sourceClip, targetVrm));
        } catch (error) {
          reject(error);
        }
      },
      undefined,
      reject,
    );
  });
}

/** Nạp một clip animation theo phần mở rộng (`.vrma` dùng VRMA loader, còn lại dùng Mixamo FBX). */
export function loadAvatarClip(path: string, targetVrm: VRM): Promise<RetargetedClip> {
  return isVrmaPath(path) ? loadVrmaClip(path, targetVrm) : loadMixamoClip(path, targetVrm);
}

export async function loadMixamoAnimationSet(
  targetVrm: VRM,
  paths: Partial<Record<AvatarClipState, string>> = DEFAULT_MIXAMO_CLIP_PATHS,
  loader: (path: string, vrm: VRM) => Promise<RetargetedClip> = loadAvatarClip,
): Promise<{
  clips: Partial<Record<AvatarClipState, RetargetedClip>>;
  failures: Partial<Record<AvatarClipState, string>>;
}> {
  const clips: Partial<Record<AvatarClipState, RetargetedClip>> = {};
  const failures: Partial<Record<AvatarClipState, string>> = {};
  const entries = Object.entries(paths) as [AvatarClipState, string][];

  await Promise.all(entries.map(async ([state, path]) => {
    try {
      clips[state] = await loader(path, targetVrm);
    } catch (error) {
      failures[state] = error instanceof Error ? error.message : String(error);
    }
  }));

  return { clips, failures };
}
