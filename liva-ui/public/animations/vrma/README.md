# VRMA Animation Assets (`@pixiv/three-vrm-animation`)

Bộ 28 file `.vrma` (glTF 2.0 + `VRMC_vrm_animation`) được đồng bộ từ `LIVA-assets/3d/animations/vrma/`:

- **Nguồn tạo:** `blender/build_clips.py` (tác giả LIVA tạo trực tiếp bằng Blender Python API, không sử dụng dữ liệu Mixamo hay motion-capture bên thứ ba).
- **Giấy phép:** Theo giấy phép chung của repository (tài sản gốc của dự án).
- **Nội dung track trong file:** Chuẩn hoá 20 xương humanoid (`hips`, `spine`, `chest`, `neck`, `head`, `left/right` cánh tay & chân) và tịnh tiến `hips`.
- **Áp dụng tại runtime (`liva-ui`):** `vrmaClipLoader.ts` dùng `@pixiv/three-vrm-animation` (`VRMAnimationLoaderPlugin`, `createVRMAnimationHumanoidTracks`), gắn `VRMLookAtQuaternionProxy` khi `vrm.lookAt` tồn tại, và lọc track về đúng `CONTROLLED_BONES` (không ghi đè `spine`/`chest`/`neck`/`head` để giữ tách biệt lớp thở & nhìn theo con trỏ).

## Danh sách 28 clip

`bow.vrma`, `cheer.vrma`, `clap.vrma`, `dance_sway.vrma`, `goodbye.vrma`, `greet.vrma`, `hands_on_hips.vrma`, `happy.vrma`, `head_shake.vrma`, `idle_breathe.vrma`, `idle_look_around.vrma`, `idle_sway.vrma`, `jump_small.vrma`, `lean_peek.vrma`, `listen.vrma`, `nod.vrma`, `point.vrma`, `run.vrma`, `sad.vrma`, `shy.vrma`, `sleepy.vrma`, `stretch.vrma`, `surprised.vrma`, `talk.vrma`, `think.vrma`, `walk.vrma`, `wave.vrma`, `yawn.vrma`.
