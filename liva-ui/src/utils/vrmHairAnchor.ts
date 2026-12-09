import * as THREE from 'three';

/**
 * Neo tóc phía trước mặt (tóc mái, các lọn rủ hai bên) vào khung của đầu.
 *
 * Mặc định, mọi khớp spring bone của three-vrm tính trong không gian thế giới (`center = null`).
 * Khi avatar bị kéo nhanh, bị nhấc lên lắc hoặc nghiêng thân, tóc mái ngắn trước trán bị
 * quán tính hất ngang qua mắt. Trên Pi 5 (09/12/2026), với Lyra, 9/12 khung chụp lúc lắc
 * có tóc mái che mắt. Đặt `center` của các chuỗi này về xương đầu thì spring chỉ còn phản
 * ứng với chuyển động tương đối so với đầu: đầu cúi, quay vẫn làm tóc đung đưa, nhưng cả
 * thân bị kéo đi thì tóc mái đi theo đầu. Đo lại sau khi sửa: 0/12 khung.
 *
 * Tóc sau lưng vẫn tính theo thế giới, để còn bay theo khi đi, chạy hoặc bị lắc.
 *
 * Chọn chuỗi theo hình học chứ không theo tên xương, vì mỗi avatar đặt tên khác nhau:
 * - chuỗi phải nằm dưới xương đầu;
 * - trung bình vị trí các khớp của chuỗi nằm trước tâm xương đầu ít nhất
 *   {@link FACE_HAIR_FRONT_MIN_M}, theo hướng mặt +Z (three-vrm đã xoay VRM 0.x về +Z
 *   bằng `VRMUtils.rotateVRM0`).
 *
 * Không đụng khớp đã có `center` do tác giả mô hình đặt.
 */

/** Khoảng cách tối thiểu (m) phía trước xương đầu để một chuỗi được coi là tóc trước mặt. */
export const FACE_HAIR_FRONT_MIN_M = 0.01;

/** Phần tối thiểu cần từ `VRMSpringBoneJoint` của three-vrm. */
export interface SpringJointLike {
  readonly bone: THREE.Object3D;
  center: THREE.Object3D | null;
  reset(): void;
}

/** Phần tối thiểu cần từ `VRM` của three-vrm. */
export interface HairAnchorTarget {
  readonly scene: THREE.Object3D;
  readonly humanoid?: { getRawBoneNode(name: 'head'): THREE.Object3D | null } | null;
  readonly springBoneManager?: { readonly joints: Iterable<SpringJointLike> } | null;
}

function isUnder(node: THREE.Object3D, ancestor: THREE.Object3D): boolean {
  for (let p = node.parent; p; p = p.parent) {
    if (p === ancestor) return true;
  }
  return false;
}

/**
 * Gọi một lần ngay sau khi gắn `vrm.scene` vào cây cảnh, lúc mô hình còn ở tư thế nghỉ.
 * @returns tên các xương đã được neo (rỗng nếu không có gì để neo)
 */
export function anchorFaceHairToHead(vrm: HairAnchorTarget): string[] {
  // Phòng thủ với mô hình thiếu phần (vd. VRM không có spring, hoặc đối tượng giả trong test).
  const humanoid = vrm.humanoid;
  if (!humanoid || typeof humanoid.getRawBoneNode !== 'function') return [];
  const head = humanoid.getRawBoneNode('head');
  if (!(head instanceof THREE.Object3D) || !(vrm.scene instanceof THREE.Object3D)) return [];
  const rawJoints = vrm.springBoneManager?.joints;
  if (!rawJoints || typeof (rawJoints as Iterable<SpringJointLike>)[Symbol.iterator] !== 'function') return [];
  const joints = Array.from(rawJoints).filter((j) => j?.bone instanceof THREE.Object3D);
  if (joints.length === 0) return [];

  vrm.scene.updateMatrixWorld(true);
  // Khung mặt quay về +Z: dùng cha của scene (avatarRoot), vì rotateVRM0 xoay chính vrm.scene.
  const frame = vrm.scene.parent;
  const toFrame = (v: THREE.Vector3) => (frame ? frame.worldToLocal(v) : v);
  const headPos = toFrame(head.getWorldPosition(new THREE.Vector3()));

  const hairJoints = joints.filter((j) => isUnder(j.bone, head));
  const jointBones = new Set(hairJoints.map((j) => j.bone));
  const chains = new Map<THREE.Object3D, SpringJointLike[]>();
  for (const joint of hairJoints) {
    let root = joint.bone;
    while (root.parent && jointBones.has(root.parent)) root = root.parent;
    const chain = chains.get(root);
    if (chain) chain.push(joint);
    else chains.set(root, [joint]);
  }

  const anchored: string[] = [];
  const tmp = new THREE.Vector3();
  for (const chain of chains.values()) {
    let frontSum = 0;
    for (const joint of chain) {
      frontSum += toFrame(joint.bone.getWorldPosition(tmp)).z - headPos.z;
    }
    if (frontSum / chain.length < FACE_HAIR_FRONT_MIN_M) continue;
    for (const joint of chain) {
      if (joint.center !== null) continue;
      joint.center = head;
      joint.reset();
      anchored.push(joint.bone.name);
    }
  }
  return anchored;
}
