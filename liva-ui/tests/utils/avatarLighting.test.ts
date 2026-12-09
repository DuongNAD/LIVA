import { describe, expect, it } from 'vitest';
import * as THREE from 'three';
import {
  AVATAR_TONE_MAPPING,
  TOON_AMBIENT_INTENSITY,
  TOON_KEY_INTENSITY,
  addAvatarLights,
  lightRigForModel,
  setAvatarLightRig,
} from '../../src/utils/avatarLighting';

function visibleLights(scene: THREE.Object3D): THREE.Light[] {
  return scene.children.filter(
    (child): child is THREE.Light => child instanceof THREE.Light && child.visible
  );
}

function meshWith(material: THREE.Material | THREE.Material[]): THREE.Mesh {
  return new THREE.Mesh(new THREE.BufferGeometry(), material);
}

function fakeMToon(): THREE.Material {
  const material = new THREE.MeshBasicMaterial();
  (material as unknown as { isMToonMaterial: boolean }).isMToonMaterial = true;
  return material;
}

describe('avatarLighting', () => {
  it('bộ toon: một đèn chính trắng + ambient trắng, tổng đúng π', () => {
    const scene = new THREE.Scene();
    addAvatarLights(scene, 'toon');
    const lights = visibleLights(scene);

    expect(lights.map((l) => l.type).sort()).toEqual(['AmbientLight', 'DirectionalLight']);
    expect(lights.every((l) => l.color.getHex() === 0xffffff)).toBe(true);
    expect(TOON_KEY_INTENSITY + TOON_AMBIENT_INTENSITY).toBeCloseTo(Math.PI, 10);
    expect(lights.reduce((sum, l) => sum + l.intensity, 0)).toBeCloseTo(Math.PI, 10);

    // Đèn chính ở phía trước (cùng phía camera z > 0), không chiếu từ sau hay từ dưới.
    const key = lights.find((l): l is THREE.DirectionalLight => l instanceof THREE.DirectionalLight)!;
    expect(key.position.z).toBeGreaterThan(0);
    expect(key.position.y).toBeGreaterThan(0);
  });

  it('bộ pbr giữ nguyên bộ đèn cũ cho FBX (fill #8888ff, hemisphere, đèn viền sau)', () => {
    const scene = new THREE.Scene();
    addAvatarLights(scene, 'pbr');
    const lights = visibleLights(scene);

    expect(lights).toHaveLength(5);
    expect(lights.some((l) => l instanceof THREE.HemisphereLight)).toBe(true);
    const dirs = lights.filter(
      (l): l is THREE.DirectionalLight => l instanceof THREE.DirectionalLight
    );
    expect(dirs.map((l) => l.intensity).sort()).toEqual([0.4, 0.6, 1.2]);
    expect(dirs.find((l) => l.color.getHex() === 0x8888ff)?.intensity).toBe(0.4);
    expect(dirs.some((l) => l.position.z < 0 && l.position.y > 1.5)).toBe(true);
  });

  it('đổi bộ đèn chỉ bật/tắt visible, không thêm hay bớt đèn trong scene', () => {
    const scene = new THREE.Scene();
    const lights = addAvatarLights(scene, 'toon');
    const total = scene.children.length;

    setAvatarLightRig(lights, 'pbr');
    expect(scene.children).toHaveLength(total);
    expect(lights.toon.every((l) => !l.visible)).toBe(true);
    expect(lights.pbr.every((l) => l.visible)).toBe(true);

    setAvatarLightRig(lights, 'toon');
    expect(lights.toon.every((l) => l.visible)).toBe(true);
    expect(lights.pbr.every((l) => !l.visible)).toBe(true);
  });

  it('chọn bộ đèn theo vật liệu thật của model', () => {
    const vrm = new THREE.Group();
    vrm.add(meshWith(new THREE.MeshStandardMaterial()));
    expect(lightRigForModel(vrm)).toBe('pbr');

    const child = new THREE.Group();
    child.add(meshWith([new THREE.MeshStandardMaterial(), fakeMToon()]));
    vrm.add(child);
    expect(lightRigForModel(vrm)).toBe('toon');

    expect(lightRigForModel(null)).toBe('pbr');
    expect(lightRigForModel({} as THREE.Object3D)).toBe('pbr');
  });

  it('không tone mapping (chuẩn MToon; AgX làm Lyra xám và nhạt màu)', () => {
    expect(AVATAR_TONE_MAPPING).toBe(THREE.NoToneMapping);
  });
});
