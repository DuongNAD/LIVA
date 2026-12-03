import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import type { VRM } from "@pixiv/three-vrm";
import {
  createVRMAnimationClip,
  type VRMAnimation,
  VRMAnimationLoaderPlugin,
  VRMLookAtQuaternionProxy,
} from "@pixiv/three-vrm-animation";
import { CONTROLLED_BONES, type ControlledBone, type RetargetedClip } from "./mixamoRetarget";

const DEFAULT_LOOKAT_PROXY_NAME = "VRMLookAtQuaternionProxy";
const QUATERNION_SUFFIX = ".quaternion";

export interface VrmaKeyframeTrackLike {
  name: string;
  times: ArrayLike<number>;
  values: ArrayLike<number>;
}

export interface VrmaAnimationClipLike {
  name: string;
  duration: number;
  tracks: VrmaKeyframeTrackLike[];
}

interface GltfSceneResult {
  userData?: Record<string, unknown>;
  animations?: Array<{ name?: string }>;
}

interface GltfLoaderWithParse extends GLTFLoader {
  parse?: (
    data: ArrayBuffer | string,
    path: string,
    onLoad: (gltf: GltfSceneResult) => void,
    onError?: (error: unknown) => void,
  ) => void;
}

interface SceneWithChildren {
  children?: unknown[];
  add?: (...objects: unknown[]) => void;
}

/** Kiểm tra đường dẫn có đuôi `.vrma` (bỏ qua query/hash và không phân biệt hoa thường). */
export function isVrmaPath(path: string): boolean {
  const clean = path.trim().split(/[?#]/, 1)[0] ?? "";
  return clean.toLowerCase().endsWith(".vrma");
}

/**
 * Đảm bảo `targetVrm.scene` có sẵn `VRMLookAtQuaternionProxy` đặt tên chuẩn trước khi gọi
 * `createVRMAnimationClip` (tắt cảnh báo thiếu/thiếu tên proxy của `@pixiv/three-vrm-animation`).
 */
export function ensureVrmLookAtQuaternionProxy(targetVrm: VRM): VRMLookAtQuaternionProxy | null {
  if (!targetVrm.lookAt || !targetVrm.scene) return null;

  const scene = targetVrm.scene as unknown as SceneWithChildren;
  const children = Array.isArray(scene.children) ? scene.children : [];
  const existing = children.find(
    (child: unknown): child is VRMLookAtQuaternionProxy =>
      child instanceof VRMLookAtQuaternionProxy ||
      (typeof child === "object" &&
        child !== null &&
        (child as { type?: string }).type === DEFAULT_LOOKAT_PROXY_NAME),
  );
  if (existing) {
    if (!existing.name) existing.name = DEFAULT_LOOKAT_PROXY_NAME;
    return existing;
  }

  const proxy = new VRMLookAtQuaternionProxy(targetVrm.lookAt);
  proxy.name = DEFAULT_LOOKAT_PROXY_NAME;
  scene.add?.(proxy);
  return proxy;
}

/**
 * Đổi các track `.quaternion` của xương chuẩn hoá trong `CONTROLLED_BONES` từ một `AnimationClip`
 * sang định dạng `RetargetedClip` dùng chung với `sampleRetargetedClip`.
 */
export function vrmAnimationClipToRetargetedClip(
  animationClip: VrmaAnimationClipLike,
  targetVrm: VRM,
  clipName = animationClip.name || "vrma",
): RetargetedClip {
  const nodeToBone = new Map<string, ControlledBone>();
  for (const bone of CONTROLLED_BONES) {
    const node = targetVrm.humanoid.getNormalizedBoneNode(bone);
    if (node?.name) nodeToBone.set(node.name, bone);
  }

  const tracks: RetargetedClip["tracks"] = {};
  for (const track of animationClip.tracks) {
    if (!track.name.endsWith(QUATERNION_SUFFIX)) continue;
    const nodeName = track.name.slice(0, -QUATERNION_SUFFIX.length);
    const bone = nodeToBone.get(nodeName);
    if (!bone) continue;
    tracks[bone] = {
      times: Array.from(track.times),
      values: Array.from(track.values),
    };
  }

  if (Object.keys(tracks).length === 0) {
    throw new Error(`VRMA clip "${clipName}" has no mapped controlled humanoid quaternion tracks`);
  }

  return {
    name: clipName,
    duration: animationClip.duration,
    tracks,
  };
}

/** Chuyển `VRMAnimation` sang `RetargetedClip` qua `createVRMAnimationClip` (đã tạo sẵn lookAt proxy). */
export function extractVrmaRetargetedClip(
  vrmAnimation: VRMAnimation,
  targetVrm: VRM,
  clipName = "vrma",
): RetargetedClip {
  ensureVrmLookAtQuaternionProxy(targetVrm);
  const animationClip = createVRMAnimationClip(
    vrmAnimation,
    targetVrm,
  ) as unknown as VrmaAnimationClipLike;
  return vrmAnimationClipToRetargetedClip(animationClip, targetVrm, clipName);
}

function resolveClipName(pathHint?: string, gltf?: GltfSceneResult): string {
  const clean = (pathHint ?? "").trim().split(/[?#]/, 1)[0] ?? "";
  const base = clean.split("/").pop()?.replace(/\.vrma$/i, "");
  if (base) return base;
  const gltfName = gltf?.animations?.[0]?.name?.trim();
  return gltfName || "vrma";
}

function createVrmaGltfLoader(): GLTFLoader {
  const loader = new GLTFLoader();
  loader.register((parser) => new VRMAnimationLoaderPlugin(parser as never));
  return loader;
}

function finishLoadedVrma(gltf: GltfSceneResult, targetVrm: VRM, pathHint?: string): RetargetedClip {
  const vrmAnimations = (gltf.userData?.vrmAnimations ?? []) as VRMAnimation[];
  const vrmAnimation = vrmAnimations[0];
  if (!vrmAnimation) {
    throw new Error(`VRMA "${pathHint ?? "buffer"}" does not contain a VRMAnimation`);
  }
  return extractVrmaRetargetedClip(vrmAnimation, targetVrm, resolveClipName(pathHint, gltf));
}

function normalizeArrayBuffer(input: ArrayBuffer | ArrayBufferView): ArrayBuffer {
  if (input instanceof ArrayBuffer) return input;
  const view = ArrayBuffer.isView(input)
    ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength)
    : new Uint8Array(input);
  const copy = new Uint8Array(view.byteLength);
  copy.set(view);
  return copy.buffer;
}

/** Phân tích buffer `.vrma` đã tải sẵn thành `RetargetedClip` khớp VRM đích (tiện cho test Node & worker). */
export function parseVrmaBuffer(
  buffer: ArrayBuffer | ArrayBufferView,
  targetVrm: VRM,
  pathHint?: string,
): Promise<RetargetedClip> {
  const loader = createVrmaGltfLoader() as GltfLoaderWithParse;
  const normalized = normalizeArrayBuffer(buffer);
  return new Promise((resolve, reject) => {
    if (typeof loader.parse !== "function") {
      reject(new Error("GLTFLoader.parse is unavailable in this environment"));
      return;
    }
    loader.parse(
      normalized,
      "",
      (gltf: GltfSceneResult) => {
        try {
          resolve(finishLoadedVrma(gltf, targetVrm, pathHint));
        } catch (error) {
          reject(error);
        }
      },
      reject,
    );
  });
}

/** Nạp file `.vrma` từ URL qua `GLTFLoader` + `VRMAnimationLoaderPlugin`. */
export function loadVrmaClip(path: string, targetVrm: VRM): Promise<RetargetedClip> {
  const loader = createVrmaGltfLoader();
  return new Promise((resolve, reject) => {
    loader.load(
      path,
      (gltf) => {
        try {
          resolve(finishLoadedVrma(gltf as unknown as GltfSceneResult, targetVrm, path));
        } catch (error) {
          reject(error);
        }
      },
      undefined,
      reject,
    );
  });
}
