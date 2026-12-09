/**
 * avatarLighting.ts — Bộ đèn và tone mapping của trình vẽ avatar, tách theo loại vật liệu
 * ======================================================================================
 * Dùng chung cho cả hai đường vẽ: worker (`avatarWorker.ts`) và đường dự phòng (`use3DModel.ts`).
 *
 * **Vì sao MToon cần bộ đèn riêng.** Trong three-vrm 3.x, MToon không nhân màu với cos góc như
 * vật liệu PBR. Mỗi đèn hướng cộng `màuĐèn / π` nhân với màu vật liệu vào MỌI điểm ảnh: phía
 * được chiếu lấy màu lit (texture), phía khuất lấy `shadeColorFactor` × texture. Ambient và
 * hemisphere cũng cộng `cường độ / π` × texture. Vậy màu ra ≈ texture × (tổng cường độ / π).
 *
 * Bộ đèn cũ (ambient 0.5 + hemisphere 0.6 + đèn chính 1.2 + fill `#8888ff` 0.4 + đèn sau 0.6)
 * cho Lyra (texture Tripo đã vẽ sẵn bóng) lệch trung bình 12 mức trên 255 so với texture gốc, và
 * ngả xanh tím: B−R +15.9, trong khi chính texture chỉ +2.8 (đo 09/12/2026 bằng trang thử riêng,
 * three r184, ảnh 810×1440, so với cùng cảnh vẽ bằng `MeshBasicMaterial`). Nguyên nhân: đèn fill
 * ngả xanh, đèn sau cộng `shadeColorFactor` (vốn hơi tím) lên cả mặt trước, nửa dưới hemisphere
 * xám đậm.
 *
 * Bộ `toon`: một đèn chính trắng gần chính diện + ambient nhỏ, tổng đúng π. Phía được chiếu ra
 * đúng màu texture; phía khuất chỉ tối đi theo `shadeColorFactor` của chính model. Đo cùng cảnh:
 * lệch trung bình 2.3 mức, B−R +3.8 (phần chênh còn lại gần như toàn bộ đến từ viền rim của vật
 * liệu, do file VRM quyết định chứ không phải app).
 *
 * Bộ `pbr` giữ nguyên bộ đèn cũ cho model FBX/PBR (Tripo FBX), vì `MeshStandardMaterial` có nhân
 * cos góc nên cần đèn phụ để mặt dưới không tối.
 *
 * Hai bộ cùng nằm sẵn trong scene và chỉ bật/tắt `visible`. three.js bỏ qua đèn ẩn khi dựng
 * shader, nên bộ `toon` chỉ tính 1 đèn hướng thay vì 3 (shader MToon rẻ hơn), và không thêm
 * draw call nào.
 *
 * **Tone mapping: `NoToneMapping`.** Đã so `AgXToneMapping` (MToon của three-vrm có
 * `#include <tonemapping_fragment>` nên AgX có tác dụng): ở exposure 1 Lyra xám và nhạt hẳn
 * (lệch 35 mức), tăng exposure lên 1.7 vẫn lệch 15–19 mức và mất sắc ấm của da (B−R +1.6);
 * `NeutralToneMapping` tối đi khoảng 7 mức. Texture Tripo là ảnh màu đã vẽ sẵn cho màn hình,
 * MToon với tổng đèn π cho giá trị không vượt 1, nên đường cong tone mapping chỉ nén và làm
 * nhạt màu. Không tone mapping là chuẩn của MToon và cũng rẻ nhất trên Pi 5.
 */
import * as THREE from 'three';

export type AvatarLightRig = 'toon' | 'pbr';

/** Cường độ đèn chính của bộ `toon` (đơn vị three.js r155+: đèn 1 cho 1/π trên mặt trắng). */
export const TOON_KEY_INTENSITY = 2.7;
/** Ambient của bộ `toon`: phần còn lại để tổng đúng π, làm dịu phía khuất mà không đổi màu phía sáng. */
export const TOON_AMBIENT_INTENSITY = Math.PI - TOON_KEY_INTENSITY;
/**
 * Hướng đèn chính `toon`: hơi phải, hơi cao, gần trục camera (camera ở z = 5.8). Gần chính diện để
 * mặt và thân không bị chồng thêm một vùng bóng toon lên phần bóng đã vẽ trong texture.
 */
export const TOON_KEY_POSITION: Readonly<[number, number, number]> = [0.5, 1.5, 2];

/** Tone mapping của renderer avatar (xem chú thích đầu file vì sao không dùng AgX). */
export const AVATAR_TONE_MAPPING = THREE.NoToneMapping;

export interface AvatarLights {
  readonly toon: readonly THREE.Light[];
  readonly pbr: readonly THREE.Light[];
}

function createToonLights(): THREE.Light[] {
  const key = new THREE.DirectionalLight(0xffffff, TOON_KEY_INTENSITY);
  key.name = 'avatarToonKey';
  key.position.set(...TOON_KEY_POSITION);
  const ambient = new THREE.AmbientLight(0xffffff, TOON_AMBIENT_INTENSITY);
  ambient.name = 'avatarToonAmbient';
  return [key, ambient];
}

/** Bộ đèn cũ, giữ nguyên số liệu cho FBX/PBR. */
function createPbrLights(): THREE.Light[] {
  const ambient = new THREE.AmbientLight(0xffffff, 0.5);
  const hemi = new THREE.HemisphereLight(0xffffff, 0x444444, 0.6);
  const dir = new THREE.DirectionalLight(0xffffff, 1.2);
  dir.position.set(1, 1.5, 1);
  // Đèn phụ từ dưới (giúp mặt dưới của FBX PBR không bị tối).
  const fill = new THREE.DirectionalLight(0x8888ff, 0.4);
  fill.position.set(-1, -0.5, 0.5);
  // Đèn viền từ sau-trên chiếu về camera (tách bóng avatar khỏi desktop).
  const rim = new THREE.DirectionalLight(0xffffff, 0.6);
  rim.position.set(0, 2.5, -2.0);
  return [ambient, hemi, dir, fill, rim];
}

/** Bật đúng một bộ đèn, tắt bộ còn lại. */
export function setAvatarLightRig(lights: AvatarLights, rig: AvatarLightRig): void {
  for (const light of lights.toon) light.visible = rig === 'toon';
  for (const light of lights.pbr) light.visible = rig === 'pbr';
}

/** Thêm cả hai bộ đèn vào scene (một lần), bật bộ `rig`. */
export function addAvatarLights(scene: THREE.Object3D, rig: AvatarLightRig): AvatarLights {
  const lights: AvatarLights = { toon: createToonLights(), pbr: createPbrLights() };
  for (const light of [...lights.toon, ...lights.pbr]) scene.add(light);
  setAvatarLightRig(lights, rig);
  return lights;
}

/**
 * Chọn bộ đèn theo vật liệu thực có trong model: có ít nhất một vật liệu MToon thì `toon`,
 * còn lại (VRM toàn vật liệu glTF chuẩn, FBX) thì `pbr`.
 */
export function lightRigForModel(root: THREE.Object3D | null | undefined): AvatarLightRig {
  if (!root || typeof root.traverse !== 'function') return 'pbr';
  let hasMToon = false;
  root.traverse((obj) => {
    if (hasMToon) return;
    const material = (obj as { material?: unknown }).material;
    const materials = Array.isArray(material) ? material : [material];
    hasMToon = materials.some(
      (m) => !!m && (m as { isMToonMaterial?: boolean }).isMToonMaterial === true
    );
  });
  return hasMToon ? 'toon' : 'pbr';
}
