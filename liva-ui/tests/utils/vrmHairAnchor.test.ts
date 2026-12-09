import * as THREE from 'three';
import { describe, expect, it, vi } from 'vitest';
import { anchorFaceHairToHead, type SpringJointLike } from '../../src/utils/vrmHairAnchor';

/** Dựng chuỗi xương con nối tiếp nhau dưới `parent`, mỗi khớp đặt ở vị trí cục bộ cho trước. */
function chain(parent: THREE.Object3D, name: string, offsets: [number, number, number][]): THREE.Object3D[] {
  const bones: THREE.Object3D[] = [];
  let p = parent;
  offsets.forEach((o, i) => {
    const b = new THREE.Object3D();
    b.name = `${name}_${i + 1}`;
    b.position.set(...o);
    p.add(b);
    bones.push(b);
    p = b;
  });
  return bones;
}

const joint = (bone: THREE.Object3D, center: THREE.Object3D | null = null): SpringJointLike => ({
  bone,
  center,
  reset: vi.fn(),
});

/** Avatar giả: avatarRoot → scene → hips → head, tóc treo dưới head; `facing` = hướng mặt trong scene. */
function buildAvatar(facing: 1 | -1) {
  const avatarRoot = new THREE.Object3D();
  const scene = new THREE.Object3D();
  avatarRoot.add(scene);
  if (facing === -1) scene.rotation.y = Math.PI; // như VRMUtils.rotateVRM0
  const hips = new THREE.Object3D();
  hips.position.set(0, 1, 0);
  scene.add(hips);
  const head = new THREE.Object3D();
  head.name = 'head';
  head.position.set(0, 0.45, 0);
  hips.add(head);
  const f = facing;
  const bang = chain(head, 'bang', [[0, 0.12, 0.08 * f], [0, -0.03, 0.01 * f]]);
  const side = chain(head, 'side', [[0.06, 0.02, 0.03 * f], [0, -0.1, 0.02 * f], [0, -0.1, 0]]);
  const back = chain(head, 'back', [[0, 0.05, -0.08 * f], [0, -0.15, -0.02 * f], [0, -0.15, 0]]);
  const preset = chain(head, 'preset', [[-0.05, 0.1, 0.07 * f]]);
  const skirt = chain(hips, 'skirt', [[0, -0.1, 0.12 * f], [0, -0.1, 0.02 * f]]);
  const presetCenter = new THREE.Object3D();
  const joints = [
    ...bang.map((b) => joint(b)),
    ...side.map((b) => joint(b)),
    ...back.map((b) => joint(b)),
    joint(preset[0], presetCenter),
    ...skirt.map((b) => joint(b)),
  ];
  const vrm = {
    scene,
    humanoid: { getRawBoneNode: (name: 'head') => (name === 'head' ? head : null) },
    springBoneManager: { joints: new Set(joints) },
  };
  return { vrm, head, joints, presetCenter };
}

describe('anchorFaceHairToHead', () => {
  it.each([
    ['VRM 1.0 (mặt quay +Z)', 1 as const],
    ['VRM 0.x đã rotateVRM0 (scene xoay 180°)', -1 as const],
  ])('%s: chỉ neo các chuỗi tóc trước mặt vào đầu, gọi reset từng khớp', (_label, facing) => {
    const { vrm, head, joints, presetCenter } = buildAvatar(facing);
    const anchored = anchorFaceHairToHead(vrm);

    expect(anchored.sort()).toEqual(['bang_1', 'bang_2', 'side_1', 'side_2', 'side_3']);
    for (const j of joints) {
      const name = j.bone.name;
      if (name.startsWith('bang') || name.startsWith('side')) {
        expect(j.center).toBe(head);
        expect(j.reset).toHaveBeenCalledTimes(1);
      } else if (name.startsWith('preset')) {
        expect(j.center).toBe(presetCenter); // tác giả mô hình đã đặt center thì giữ nguyên
        expect(j.reset).not.toHaveBeenCalled();
      } else {
        expect(j.center).toBeNull(); // tóc sau lưng và váy (không dưới đầu) vẫn tính theo thế giới
        expect(j.reset).not.toHaveBeenCalled();
      }
    }
  });

  it('không có xương đầu hoặc không có spring thì không làm gì', () => {
    const { vrm } = buildAvatar(1);
    expect(anchorFaceHairToHead({ ...vrm, humanoid: { getRawBoneNode: () => null } })).toEqual([]);
    expect(anchorFaceHairToHead({ ...vrm, springBoneManager: null })).toEqual([]);
    expect(anchorFaceHairToHead({ scene: new THREE.Object3D() })).toEqual([]);
  });
});
