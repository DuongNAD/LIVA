import { describe, expect, it } from 'vitest';
import {
  azimuthFromMicArrayDeg,
  buildOffAxisProjectionMatrix,
  clamp,
  computeCameraToLyraEyeOffsetMm,
  computeGazeRigFromEye,
  DEFAULT_CUP_OFF_AXIS_CONFIG,
  CupOffAxisParallaxController,
  faceObservationFromNormalized,
  gazeAnglesToViewerEye3D,
  REV_6_2_CAMERA_MOUNT,
  REV_6_2_SCREEN_GEOMETRY,
  type FaceObservation,
  type Vec3Mm,
} from '../../src/cup/cupOffAxisParallax';

const OK = { consentGranted: true, shutterClosed: false };
const W = REV_6_2_SCREEN_GEOMETRY.widthMm;
const H = REV_6_2_SCREEN_GEOMETRY.heightMm;

/** Chiếu một điểm (hệ màn hình) qua camera đặt tại `eye`, hướng −Z, trả NDC. */
function toNdc(m: readonly number[], p: Vec3Mm, eye: Vec3Mm) {
  const cx = p.x - eye.x;
  const cy = p.y - eye.y;
  const cz = p.z - eye.z;
  const x = m[0] * cx + m[4] * cy + m[8] * cz + m[12];
  const y = m[1] * cx + m[5] * cy + m[9] * cz + m[13];
  const z = m[2] * cx + m[6] * cy + m[10] * cz + m[14];
  const w = m[3] * cx + m[7] * cy + m[11] * cz + m[15];
  return { x: x / w, y: y / w, z: z / w };
}

const face = (id: string, yawDeg: number, distanceMm: number, pitchDeg = 0): FaceObservation => ({
  id,
  yawRad: (yawDeg * Math.PI) / 180,
  pitchRad: (pitchDeg * Math.PI) / 180,
  distanceMm,
});

describe('Hình học Rev 6.2 & ma trận chiếu lệch trục', () => {
  it('camera cao hơn mắt Lyra ~69 mm (không phải mặc định 95 mm)', () => {
    expect(computeCameraToLyraEyeOffsetMm(REV_6_2_SCREEN_GEOMETRY, REV_6_2_CAMERA_MOUNT)).toBeCloseTo(69.0, 1);
  });

  it('4 góc màn luôn ánh xạ đúng NDC ±1 với mọi vị trí mắt', () => {
    for (const eye of [
      { x: 0, y: 0, z: 600 },
      { x: 240, y: 120, z: 450 },
      { x: -180, y: -90, z: 850 },
    ]) {
      const m = buildOffAxisProjectionMatrix(eye, W, H, 20, 3000);
      for (const [px, py] of [[-1, -1], [1, -1], [1, 1], [-1, 1]]) {
        const ndc = toNdc(m, { x: (px * W) / 2, y: (py * H) / 2, z: 0 }, eye);
        expect(ndc.x).toBeCloseTo(px, 5);
        expect(ndc.y).toBeCloseTo(py, 5);
      }
    }
  });

  it('mắt ở giữa → chiếu đối xứng', () => {
    const m = buildOffAxisProjectionMatrix({ x: 0, y: 0, z: 600 }, W, H, 20, 3000);
    expect(m[8]).toBeCloseTo(0, 9);
    expect(m[9]).toBeCloseTo(0, 9);
    expect(m[11]).toBe(-1);
  });

  it('vật sau mặt kính dịch cùng chiều người xem (thị sai đúng)', () => {
    const eye = { x: 180, y: 0, z: 500 };
    const m = buildOffAxisProjectionMatrix(eye, W, H, 20, 3000);
    expect(toNdc(m, { x: 0, y: 0, z: -40 }, eye).x).toBeGreaterThan(0.2);
  });

  it('[hồi quy 6.2] cảnh đơn vị mét: Lyra sau kính 40 mm nằm TRONG khối nhìn', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    const out = ctrl.update({ nowMs: 0, privacy: OK });
    const ndc = toNdc(out.projectionMatrix, { x: 0, y: 0, z: -0.04 }, out.cameraPositionScene);
    expect(Math.abs(ndc.z)).toBeLessThan(1);
    // Góc màn (đơn vị mét) vẫn ra NDC ±1
    const corner = toNdc(out.projectionMatrix, { x: (W / 2) * 0.001, y: (H / 2) * 0.001, z: 0 }, out.cameraPositionScene);
    expect(corner.x).toBeCloseTo(1, 5);
    expect(corner.y).toBeCloseTo(1, 5);
  });

  it('khử góc ngước +8° của camera', () => {
    const eye = gazeAnglesToViewerEye3D({ yawRad: 0, pitchRad: 0, distanceMm: 600 }, REV_6_2_CAMERA_MOUNT);
    const t = (8 * Math.PI) / 180;
    expect(eye.x).toBeCloseTo(0, 6);
    expect(eye.y).toBeCloseTo(108 + 600 * Math.sin(t), 4);
    expect(eye.z).toBeCloseTo(62.8 + 600 * Math.cos(t), 4);
  });

  it('pinhole: điểm ảnh → quan sát → toạ độ 3D đi lại khớp nhau', () => {
    const mount = { ...REV_6_2_CAMERA_MOUNT, tiltUpDeg: 0, offsetYMm: 0, forwardZMm: 0, invertHorizontal: false };
    const tanH = Math.tan((mount.hFovDeg / 2) * (Math.PI / 180));
    // Mặt rộng 145 mm ở độ sâu 700 mm, lệch phải 200 mm, cao 100 mm
    const depth = 700;
    const obs = faceObservationFromNormalized(
      { id: 'a', centerX: 0.5 + 200 / depth / (2 * tanH), centerY: 0.5 - 100 / depth / (2 * Math.tan((mount.vFovDeg / 2) * (Math.PI / 180))), faceWidth: 145 / (2 * depth * tanH) },
      mount,
    );
    const eye = gazeAnglesToViewerEye3D(obs, mount);
    expect(eye.x).toBeCloseTo(200, 3);
    expect(eye.y).toBeCloseTo(100, 3);
    expect(eye.z).toBeCloseTo(700, 3);
  });
});

describe('Chọn người: DoA, giữ mục tiêu, ghép lại id', () => {
  it('[hồi quy 6.2] DoA chọn người đang nói → ÁNH NHÌN theo đúng người đó', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    const near = face('near-silent', -20, 500);
    const speaker = face('far-speaker', 24, 950);
    const az = azimuthFromMicArrayDeg(gazeAnglesToViewerEye3D(speaker, REV_6_2_CAMERA_MOUNT));
    const out = ctrl.update({
      nowMs: 0,
      privacy: OK,
      detection: { timestampMs: 0, faces: [near, speaker] },
      doa: { azimuthDeg: az + 3, userSpeaking: true },
    });
    expect(out.activeFaceId).toBe('far-speaker');
    expect(out.gazeRig.headYawRad).toBeGreaterThan(0);
  });

  it('bỏ qua DoA khi Lyra đang nói (không khoá vào loa của cốc) → chọn người gần nhất', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    const out = ctrl.update({
      nowMs: 0,
      privacy: OK,
      detection: { timestampMs: 0, faces: [face('near', -20, 500), face('far', 24, 950)] },
      doa: { azimuthDeg: 24, userSpeaking: true },
      lyraSpeaking: true,
    });
    expect(out.activeFaceId).toBe('near');
  });

  it('có trễ chuyển mục tiêu: không nhảy sang người khác trước targetSwitchHoldMs', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0, targetSwitchHoldMs: 400 });
    const a = face('a', -15, 600);
    const b = face('b', 20, 700);
    const azB = azimuthFromMicArrayDeg(gazeAnglesToViewerEye3D(b, REV_6_2_CAMERA_MOUNT));
    ctrl.update({ nowMs: 0, privacy: OK, detection: { timestampMs: 0, faces: [a, b] } });
    const ids: (string | null)[] = [];
    for (let t = 80; t <= 640; t += 80) {
      ids.push(
        ctrl.update({
          nowMs: t,
          privacy: OK,
          detection: { timestampMs: t, faces: [a, b] },
          doa: { azimuthDeg: azB, userSpeaking: true },
        }).activeFaceId,
      );
    }
    expect(ids.slice(0, 4).every((id) => id === 'a')).toBe(true); // 80..320 ms: còn giữ
    expect(ids[ids.length - 1]).toBe('b'); // sau ≥ 400 ms: chuyển
  });

  it('bộ dò đổi id nhưng cùng vị trí → vẫn là một người, không coi là chuyển mục tiêu', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    ctrl.update({ nowMs: 0, privacy: OK, detection: { timestampMs: 0, faces: [face('t1', 5, 600)] } });
    const out = ctrl.update({ nowMs: 80, privacy: OK, detection: { timestampMs: 80, faces: [face('t7', 5.5, 605)] } });
    expect(out.activeFaceId).toBe('t7');
    expect(out.parallaxSuppressionReason).toBe('none');
  });
});

describe('Bộ điều khiển: riêng tư, nhiều người, mất mặt, ngoại suy', () => {
  it('fail-closed khi đóng nắp che: tắt chỉ báo, tắt thị sai, xoá mục tiêu', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    ctrl.update({ nowMs: 0, privacy: OK, detection: { timestampMs: 0, faces: [face('u', 10, 550)] } });
    const out = ctrl.update({
      nowMs: 40,
      privacy: { consentGranted: true, shutterClosed: true },
      detection: { timestampMs: 40, faces: [face('u', 10, 550)] },
    });
    expect(out.cameraIndicatorActive).toBe(false);
    expect(out.parallaxSuppressionReason).toBe('privacy_blocked');
    expect(out.parallaxWeight).toBe(0);
    expect(out.activeFaceId).toBeNull();
    expect(out.effectiveEyeMm.x).toBe(0);
    expect(out.gazeRig.headYawRad).toBe(0);
  });

  it('≥ 2 người xem gần → thị sai tắt dần, Lyra vẫn nhìn theo mục tiêu', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 100 });
    const u1 = face('u1', 14, 600);
    let t = 0;
    for (; t < 800; t += 40) ctrl.update({ nowMs: t, privacy: OK, detection: { timestampMs: t, faces: [u1] } });
    expect(ctrl.update({ nowMs: t, privacy: OK }).parallaxWeight).toBeGreaterThan(0.6);
    let out = ctrl.update({ nowMs: t, privacy: OK });
    for (let i = 0; i < 25; i++) {
      t += 40;
      out = ctrl.update({ nowMs: t, privacy: OK, detection: { timestampMs: t, faces: [u1, face('u2', -17, 900)] } });
    }
    expect(out.parallaxSuppressionReason).toBe('multi_viewer');
    expect(out.parallaxWeight).toBeLessThan(0.01);
    expect(Math.abs(out.gazeRig.headYawRad)).toBeGreaterThan(0.05);
  });

  it('mặt ở xa (> 1,5 m) không tính là người xem thứ hai', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    const out = ctrl.update({
      nowMs: 0,
      privacy: OK,
      detection: { timestampMs: 0, faces: [face('u1', 5, 600), face('passer-by', -30, 2400)] },
    });
    expect(out.parallaxSuppressionReason).toBe('none');
    expect(out.activeFaceId).toBe('u1');
  });

  it('mất mặt ngắn được giữ; quá lostHoldMs thì về mặc định', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0, lostHoldMs: 800 });
    ctrl.update({ nowMs: 0, privacy: OK, detection: { timestampMs: 0, faces: [face('u', 15, 600)] } });
    const held = ctrl.update({ nowMs: 500, privacy: OK, detection: { timestampMs: 500, faces: [] } });
    expect(held.activeFaceId).toBe('u');
    expect(held.parallaxSuppressionReason).toBe('none');
    const gone = ctrl.update({ nowMs: 900, privacy: OK });
    expect(gone.activeFaceId).toBeNull();
    expect(gone.parallaxSuppressionReason).toBe('no_face');
    expect(gone.effectiveEyeMm.x).toBeCloseTo(0, 6);
  });

  it('[hồi quy 6.2] camera dò 12,5 Hz, màn vẽ 25 Hz: mắt hiệu dụng di chuyển đều, không rung', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0, parallaxStrength: 1 });
    const xs: number[] = [];
    for (let frame = 0; frame < 40; frame++) {
      const t = frame * 40;
      const det = frame % 2 === 0 ? { timestampMs: t, faces: [face('u', -10 + 0.25 * frame, 600)] } : null;
      xs.push(ctrl.update({ nowMs: t, privacy: OK, detection: det }).effectiveEyeMm.x);
    }
    const steps = xs.slice(20).map((v, i) => v - xs[19 + i]);
    const mean = steps.reduce((a, b) => a + b, 0) / steps.length;
    expect(mean).toBeGreaterThan(0); // đang đi sang phải
    for (const s of steps) expect(Math.abs(s - mean)).toBeLessThan(mean * 0.5 + 0.5);
  });

  it('ngoại suy có trần độ dịch (không vọt lố khi đầu giật mạnh)', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0, parallaxStrength: 1, maxLeadDisplacementMm: 20 });
    let out = ctrl.update({ nowMs: 0, privacy: OK, detection: { timestampMs: 0, faces: [face('u', 0, 600)] } });
    out = ctrl.update({ nowMs: 40, privacy: OK, detection: { timestampMs: 40, faces: [face('u', 25, 600)] } });
    expect(Math.hypot(
      out.effectiveEyeMm.x - out.gazeEyeMm.x,
      out.effectiveEyeMm.y - out.gazeEyeMm.y,
      out.effectiveEyeMm.z - out.gazeEyeMm.z,
    )).toBeLessThanOrEqual(20 + 1e-9);
  });
});

// Các ca dưới đây thêm khi đưa module vào liva-ui (K101): phủ các nhánh 17 test gốc chưa đi qua.
describe('Nhánh biên (K101)', () => {
  it('clamp: NaN/Infinity trả cận dưới, giá trị thường thì kẹp', () => {
    expect(clamp(Number.NaN, -1, 1)).toBe(-1);
    expect(clamp(Number.POSITIVE_INFINITY, 0, 5)).toBe(0);
    expect(clamp(7, 0, 5)).toBe(5);
    expect(clamp(-7, 0, 5)).toBe(0);
    expect(clamp(3, 0, 5)).toBe(3);
  });

  it('faceObservationFromNormalized dùng giá đỡ Rev 6.2 mặc định: ảnh chưa lật gương nên mặt bên phải ảnh là bên TRÁI người xem', () => {
    const right = faceObservationFromNormalized({ id: 'r', centerX: 0.8, centerY: 0.5, faceWidth: 0.12 });
    const left = faceObservationFromNormalized({ id: 'l', centerX: 0.2, centerY: 0.5, faceWidth: 0.12 });
    expect(right.yawRad).toBeLessThan(0);
    expect(left.yawRad).toBeGreaterThan(0);
    expect(right.yawRad).toBeCloseTo(-left.yawRad, 9);
  });

  it('faceObservationFromNormalized không có / sai faceWidth → dùng khoảng cách giả định trên trục quang', () => {
    const center = faceObservationFromNormalized({ id: 'c', centerX: 0.5, centerY: 0.5 });
    expect(center.distanceMm).toBeCloseTo(DEFAULT_CUP_OFF_AXIS_CONFIG.assumedViewerDistanceMm, 6);
    for (const faceWidth of [0, -0.1, Number.NaN]) {
      const obs = faceObservationFromNormalized({ id: 'x', centerX: 0.5, centerY: 0.5, faceWidth });
      expect(obs.distanceMm).toBeCloseTo(DEFAULT_CUP_OFF_AXIS_CONFIG.assumedViewerDistanceMm, 6);
    }
    // Lệch khỏi trục quang: độ sâu giữ nguyên, khoảng cách dài ra
    const off = faceObservationFromNormalized({ id: 'o', centerX: 0.9, centerY: 0.1 });
    expect(off.distanceMm).toBeCloseTo(DEFAULT_CUP_OFF_AXIS_CONFIG.assumedViewerDistanceMm, 6);
    expect(off.pitchRad).toBeGreaterThan(0);
  });

  it('gazeAnglesToViewerEye3D: khoảng cách không hữu hạn → 600 mm; giá đỡ mặc định là Rev 6.2', () => {
    const nan = gazeAnglesToViewerEye3D({ yawRad: 0, pitchRad: 0, distanceMm: Number.NaN });
    const ref = gazeAnglesToViewerEye3D({ yawRad: 0, pitchRad: 0, distanceMm: 600 }, REV_6_2_CAMERA_MOUNT);
    expect(nan.x).toBeCloseTo(ref.x, 9);
    expect(nan.y).toBeCloseTo(ref.y, 9);
    expect(nan.z).toBeCloseTo(ref.z, 9);
  });

  it('computeGazeRigFromEye: lệch lớn thì đầu kẹp ở trần, phần dư sang UV mắt (cũng có trần)', () => {
    const rig = computeGazeRigFromEye({ x: 5000, y: 5000, z: 60 }, REV_6_2_SCREEN_GEOMETRY);
    expect(rig.headYawRad).toBeCloseTo((28 * Math.PI) / 180, 9);
    expect(rig.headPitchRad).toBeCloseTo((18 * Math.PI) / 180, 9);
    expect(rig.eyeTextureOffsetU).toBeLessThanOrEqual(0.08);
    expect(rig.eyeTextureOffsetV).toBeLessThanOrEqual(0.08);
    expect(rig.eyeTextureOffsetU).toBeGreaterThan(0);
  });

  it('controller không tham số: cấu hình mặc định, không có mặt → mắt mặc định 600 mm, lý do no_face', () => {
    const ctrl = new CupOffAxisParallaxController();
    const out = ctrl.update({ nowMs: 0, privacy: OK });
    expect(out.effectiveEyeMm).toEqual({ x: 0, y: 0, z: DEFAULT_CUP_OFF_AXIS_CONFIG.defaultViewerZMm });
    expect(out.parallaxSuppressionReason).toBe('no_face');
    expect(out.cameraIndicatorActive).toBe(true);
    expect(out.activeFaceId).toBeNull();
  });

  it('nowMs không hữu hạn → dùng mốc vẽ trước, không sinh NaN', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 100 });
    ctrl.update({ nowMs: 1000, privacy: OK, detection: { timestampMs: 1000, faces: [face('u', 10, 600)] } });
    const out = ctrl.update({ nowMs: Number.NaN, privacy: OK });
    expect(Number.isFinite(out.effectiveEyeMm.x)).toBe(true);
    expect(out.projectionMatrix.every((v) => Number.isFinite(v))).toBe(true);
    expect(out.activeFaceId).toBe('u');
    // Khung đầu tiên đã NaN: rơi về 0
    const fresh = new CupOffAxisParallaxController();
    expect(Number.isFinite(fresh.update({ nowMs: Number.NaN, privacy: OK }).parallaxWeight)).toBe(true);
  });

  it('người dùng tắt thị sai → trọng số về 0, lý do disabled_by_user, Lyra vẫn nhìn theo mặt', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    const out = ctrl.update({
      nowMs: 0,
      privacy: OK,
      parallaxEnabled: false,
      detection: { timestampMs: 0, faces: [face('u', 18, 600)] },
    });
    expect(out.parallaxSuppressionReason).toBe('disabled_by_user');
    expect(out.parallaxWeight).toBe(0);
    expect(out.activeFaceId).toBe('u');
    expect(out.gazeRig.headYawRad).toBeGreaterThan(0);
  });

  it('mặt có số đo hỏng (NaN) bị loại; chỉ còn mặt hỏng thì coi như không có ai', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    const bad: FaceObservation = { id: 'bad', yawRad: Number.NaN, pitchRad: 0, distanceMm: 600 };
    const onlyBad = ctrl.update({ nowMs: 0, privacy: OK, detection: { timestampMs: 0, faces: [bad] } });
    expect(onlyBad.activeFaceId).toBeNull();
    expect(onlyBad.parallaxSuppressionReason).toBe('no_face');
    const mixed = ctrl.update({ nowMs: 40, privacy: OK, detection: { timestampMs: 40, faces: [bad, face('ok', 5, 600)] } });
    expect(mixed.activeFaceId).toBe('ok');
  });

  it('chọn người gần nhất bất kể thứ tự trong danh sách', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    const out = ctrl.update({
      nowMs: 0,
      privacy: OK,
      detection: { timestampMs: 0, faces: [face('far', -10, 1200), face('near', 12, 550)] },
    });
    expect(out.activeFaceId).toBe('near');
  });

  it('bộ dò đổi id VÀ vị trí nhảy xa hơn bán kính ghép → coi là người mới', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0, reassociateRadiusMm: 150 });
    ctrl.update({ nowMs: 0, privacy: OK, detection: { timestampMs: 0, faces: [face('t1', -25, 600)] } });
    const out = ctrl.update({ nowMs: 80, privacy: OK, detection: { timestampMs: 80, faces: [face('t9', 25, 600)] } });
    expect(out.activeFaceId).toBe('t9');
    // Ánh nhìn đã quay sang phải nhưng không vọt lố vì vận tốc được đặt lại khi chuyển người
    expect(out.gazeRig.headYawRad).toBeLessThan((28 * Math.PI) / 180 + 1e-9);
  });

  it('reset() xoá mục tiêu, trọng số và mốc thời gian', () => {
    const ctrl = new CupOffAxisParallaxController({ blendTauMs: 0 });
    ctrl.update({ nowMs: 0, privacy: OK, detection: { timestampMs: 0, faces: [face('u', 10, 600)] } });
    expect(ctrl.update({ nowMs: 40, privacy: OK }).parallaxWeight).toBeGreaterThan(0);
    ctrl.reset();
    const out = ctrl.update({ nowMs: 80, privacy: OK });
    expect(out.activeFaceId).toBeNull();
    expect(out.gazeEyeMm).toEqual({ x: 0, y: 0, z: DEFAULT_CUP_OFF_AXIS_CONFIG.defaultViewerZMm });
    expect(out.parallaxSuppressionReason).toBe('no_face');
  });

  it('cấu hình con chỉ ghi đè trường được truyền (screen/camera/micArray)', () => {
    const ctrl = new CupOffAxisParallaxController({
      blendTauMs: 0,
      parallaxStrength: 1,
      screen: { ...REV_6_2_SCREEN_GEOMETRY, widthMm: 100 },
      micArray: { forwardZMm: 6.8, doaZeroOffsetDeg: 10, doaSign: -1 },
    });
    const out = ctrl.update({ nowMs: 0, privacy: OK });
    // Bề rộng màn 100 mm → góc phải màn (đơn vị mét) vẫn ra NDC x = 1
    const corner = toNdc(out.projectionMatrix, { x: 0.05, y: 0, z: 0 }, out.cameraPositionScene);
    expect(corner.x).toBeCloseTo(1, 5);
  });
});
