import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import {
  CupGazeFilter,
  DEFAULT_CUP_CAMERA_GEOMETRY,
  applyRadialDeadzone,
  computeEmaAlpha,
  computeOneEuroAlpha,
  estimateViewerDistanceMm,
  projectFaceToGazeAngles,
  resolveCupCameraGeometry,
} from '../../src/cup/cupGazeFilter';

describe('K81 cupGazeFilter — hình học nắp cốc & lọc nhiễu góc nhìn (N43 bước 0)', () => {
  it('chiếu góc ngang đúng quy ước gương & đảo trục camera hướng ra ngoài', () => {
    const geom = resolveCupCameraGeometry({
      cameraVerticalOffsetMm: 0,
      cameraPitchDownDeg: 0,
      invertHorizontal: true,
    });

    // Camera hướng ra ngoài (chưa lật): người xem đứng lệch trái ảnh (cx < 0.5) => nhìn sang phải (+yaw)
    const rightOfViewer = projectFaceToGazeAngles(
      { isDetected: true, centerX: 0.25, centerY: 0.5, confidence: 0.95 },
      geom
    );
    expect(rightOfViewer).not.toBeNull();
    expect(rightOfViewer!.yawDeg).toBeGreaterThan(10);
    expect(Math.abs(rightOfViewer!.pitchDeg)).toBeLessThan(0.01);

    // Nếu ảnh đã lật gương sẵn (invertHorizontal = false), dấu yaw đảo ngược chính xác
    const flippedGeom = resolveCupCameraGeometry({
      cameraVerticalOffsetMm: 0,
      cameraPitchDownDeg: 0,
      invertHorizontal: false,
    });
    const flipped = projectFaceToGazeAngles(
      { isDetected: true, centerX: 0.25, centerY: 0.5, confidence: 0.95 },
      flippedGeom
    );
    expect(flipped!.yawDeg).toBeCloseTo(-rightOfViewer!.yawDeg, 5);
  });

  it('bù thị sai dọc khi camera đặt trên nắp cao hơn tâm mắt avatar sau gương', () => {
    const geom = resolveCupCameraGeometry({
      cameraVerticalOffsetMm: 100,
      cameraPitchDownDeg: 0,
      assumedViewerDistanceMm: 700,
      verticalFovDeg: 55,
    });

    // Người xem ngồi ngang tầm mắt avatar (y_viewer = 0) sẽ xuất hiện thấp hơn tâm ảnh camera:
    // tan(alpha_cam) = -100 / 700 => cy = 0.5 - tan(alpha_cam) / (2 * tan(VFOV/2))
    const tanHalfV = Math.tan(((55 * 0.5) * Math.PI) / 180);
    const cyAtAvatarEyeLevel = 0.5 - (-100 / 700) / (2 * tanHalfV);

    const compensated = projectFaceToGazeAngles(
      { isDetected: true, centerX: 0.5, centerY: cyAtAvatarEyeLevel, confidence: 0.9 },
      geom
    );
    expect(compensated).not.toBeNull();
    expect(Math.abs(compensated!.pitchDeg)).toBeLessThan(0.1);

    // Không bù thị sai (offset = 0) ở cùng vị trí ảnh sẽ khiến avatar cúi xuống ~-8.13°
    const uncompensated = projectFaceToGazeAngles(
      { isDetected: true, centerX: 0.5, centerY: cyAtAvatarEyeLevel, confidence: 0.9 },
      resolveCupCameraGeometry({ ...geom, cameraVerticalOffsetMm: 0 })
    );
    expect(uncompensated!.pitchDeg).toBeLessThan(-7.5);
  });

  it('ước lượng khoảng cách từ bề rộng khuôn mặt và kẹp biên an toàn + kẹp góc VRM', () => {
    const nearDist = estimateViewerDistanceMm(0.8, DEFAULT_CUP_CAMERA_GEOMETRY);
    const farDist = estimateViewerDistanceMm(0.01, DEFAULT_CUP_CAMERA_GEOMETRY);
    const fallbackDist = estimateViewerDistanceMm(Number.NaN, DEFAULT_CUP_CAMERA_GEOMETRY);

    expect(nearDist).toBe(DEFAULT_CUP_CAMERA_GEOMETRY.minDistanceMm);
    expect(farDist).toBe(DEFAULT_CUP_CAMERA_GEOMETRY.maxDistanceMm);
    expect(fallbackDist).toBe(DEFAULT_CUP_CAMERA_GEOMETRY.assumedViewerDistanceMm);

    // Mẫu lệch mép cực đại bị kẹp chặt trong biên sinh lý VRM
    const extreme = projectFaceToGazeAngles(
      { isDetected: true, centerX: 0, centerY: 0, faceWidth: 0.25, confidence: 0.99 },
      resolveCupCameraGeometry({ horizontalFovDeg: 120, verticalFovDeg: 90, maxYawDeg: 35, maxPitchUpDeg: 25 })
    );
    expect(extreme!.yawDeg).toBe(35);
    expect(extreme!.pitchDeg).toBe(25);
  });

  it('từ chối mẫu không thấy mặt, độ tin cậy thấp hoặc toạ độ NaN/Infinity', () => {
    expect(projectFaceToGazeAngles({ isDetected: false, centerX: 0.5, centerY: 0.5 })).toBeNull();
    expect(
      projectFaceToGazeAngles({ isDetected: true, centerX: 0.5, centerY: 0.5, confidence: 0.3 })
    ).toBeNull();
    expect(
      projectFaceToGazeAngles({ isDetected: true, centerX: Number.NaN, centerY: 0.5 })
    ).toBeNull();
    expect(
      projectFaceToGazeAngles({ isDetected: true, centerX: 0.5, centerY: Number.POSITIVE_INFINITY })
    ).toBeNull();
  });

  it('vùng chết xuyên tâm giữ nguyên neo khi rung nhỏ và trượt mượt không nhảy bậc ngoài bán kính', () => {
    const inside = applyRadialDeadzone(1.0, 0.8, 0, 0, 1.5);
    expect(inside).toEqual({ yawDeg: 0, pitchDeg: 0 });

    // Vừa vượt biên 1.5° một chút (1.6° trên trục ngang) => chỉ dịch đúng 0.1° (không nhảy thẳng lên 1.6°)
    const justOutside = applyRadialDeadzone(1.6, 0, 0, 0, 1.5);
    expect(justOutside.yawDeg).toBeCloseTo(0.1, 6);
    expect(justOutside.pitchDeg).toBeCloseTo(0, 6);

    // Deadzone <= 0 thì đi thẳng không giữ neo
    expect(applyRadialDeadzone(2.5, -1.2, 0, 0, 0)).toEqual({ yawDeg: 2.5, pitchDeg: -1.2 });
  });

  it('lọc rung li ti ở 8 Hz (One-Euro + deadzone) giữ biên độ dao động nhỏ hơn nhiễu đầu vào nhiều lần', () => {
    const filter = new CupGazeFilter({
      geometry: { cameraVerticalOffsetMm: 0, cameraPitchDownDeg: 0 },
      deadzoneDeg: 1.5,
      smoothingMode: 'one-euro',
      oneEuroMinCutoffHz: 0.8,
      oneEuroBeta: 0.04,
    });

    // Ổn định tại góc lệch cố định (cx = 0.30) trong 2 giây ở 8 Hz
    let ts = 0;
    for (let i = 0; i < 20; i++) {
      ts += 125;
      filter.update({ isDetected: true, centerX: 0.3, centerY: 0.5, confidence: 0.95 }, ts);
    }
    const settledYaw = filter.getOutput().yawDeg;
    expect(settledYaw).toBeGreaterThan(10);

    // Tiêm rung ±0.012 chuẩn hoá (~±0.95°, biên độ đỉnh-đỉnh ~1.90°; trong vòng 1.5° deadzone) ở 8 Hz
    const rawYaws: number[] = [];
    const filteredYaws: number[] = [];
    for (let i = 0; i < 20; i++) {
      ts += 125;
      const jitter = i % 2 === 0 ? 0.012 : -0.012;
      const sample = {
        isDetected: true,
        centerX: 0.3 + jitter,
        centerY: 0.5 + jitter * 0.5,
        confidence: 0.95,
      };
      const raw = projectFaceToGazeAngles(
        sample,
        resolveCupCameraGeometry({ cameraVerticalOffsetMm: 0, cameraPitchDownDeg: 0 })
      )!;
      rawYaws.push(raw.yawDeg);
      const out = filter.update(sample, ts);
      filteredYaws.push(out.yawDeg);
    }
    const rawPeakToPeak = Math.max(...rawYaws) - Math.min(...rawYaws);
    // Sau pha chuyển neo ban đầu (4 khung đầu), trạng thái ổn định gần như không rung
    const steadySamples = filteredYaws.slice(6);
    const steadyPeakToPeak = Math.max(...steadySamples) - Math.min(...steadySamples);
    expect(rawPeakToPeak).toBeGreaterThan(1.5);
    expect(steadyPeakToPeak).toBeLessThan(0.15);
    expect(steadyPeakToPeak).toBeLessThan(rawPeakToPeak / 10);
  });

  it('One-Euro bám theo bước nhảy lớn nhanh hơn khi hệ số beta > 0 và chế độ EMA hoạt động độc lập dt', () => {
    const fastOneEuro = new CupGazeFilter({
      geometry: { cameraVerticalOffsetMm: 0, cameraPitchDownDeg: 0 },
      deadzoneDeg: 0,
      smoothingMode: 'one-euro',
      oneEuroMinCutoffHz: 0.5,
      oneEuroBeta: 0.12,
    });
    const slowOneEuro = new CupGazeFilter({
      geometry: { cameraVerticalOffsetMm: 0, cameraPitchDownDeg: 0 },
      deadzoneDeg: 0,
      smoothingMode: 'one-euro',
      oneEuroMinCutoffHz: 0.5,
      oneEuroBeta: 0,
    });

    // Bước nhảy từ giữa sang lệch phải mạnh (cx = 0.15) sau 3 khung ở 8 Hz (375 ms)
    fastOneEuro.update({ isDetected: true, centerX: 0.5, centerY: 0.5 }, 0);
    slowOneEuro.update({ isDetected: true, centerX: 0.5, centerY: 0.5 }, 0);
    let fastOut = fastOneEuro.getOutput();
    let slowOut = slowOneEuro.getOutput();
    for (let i = 1; i <= 3; i++) {
      fastOut = fastOneEuro.update({ isDetected: true, centerX: 0.15, centerY: 0.5 }, i * 125);
      slowOut = slowOneEuro.update({ isDetected: true, centerX: 0.15, centerY: 0.5 }, i * 125);
    }
    expect(fastOut.yawDeg).toBeGreaterThan(slowOut.yawDeg);
    expect(fastOut.normalizedX).toBeGreaterThan(0);
    expect(fastOut.normalizedX).toBeLessThanOrEqual(1);

    // Chế độ EMA: 2 bước 100 ms tương đương 1 bước 200 ms với cùng đích tĩnh
    const emaA = new CupGazeFilter({
      geometry: { cameraVerticalOffsetMm: 0, cameraPitchDownDeg: 0 },
      deadzoneDeg: 0,
      smoothingMode: 'ema',
      emaTauSec: 0.2,
    });
    const emaB = new CupGazeFilter({
      geometry: { cameraVerticalOffsetMm: 0, cameraPitchDownDeg: 0 },
      deadzoneDeg: 0,
      smoothingMode: 'ema',
      emaTauSec: 0.2,
    });
    emaA.update({ isDetected: true, centerX: 0.5, centerY: 0.5 }, 0);
    emaB.update({ isDetected: true, centerX: 0.5, centerY: 0.5 }, 0);
    emaA.update({ isDetected: true, centerX: 0.2, centerY: 0.5 }, 100);
    const outA = emaA.update({ isDetected: true, centerX: 0.2, centerY: 0.5 }, 200);
    const outB = emaB.update({ isDetected: true, centerX: 0.2, centerY: 0.5 }, 200);
    expect(outA.yawDeg).toBeCloseTo(outB.yawDeg, 5);
    expect(computeOneEuroAlpha(1, 0.125)).toBeGreaterThan(0);
    expect(computeEmaAlpha(0, 0.125)).toBe(1);
  });

  it('mất mặt: giữ nguyên hướng nhìn trong holdDurationMs rồi trôi mượt về (0°, 0°) và chốt centered', () => {
    const filter = new CupGazeFilter({
      geometry: { cameraVerticalOffsetMm: 0, cameraPitchDownDeg: 0 },
      deadzoneDeg: 0,
      smoothingMode: 'ema',
      emaTauSec: 0.05,
      holdDurationMs: 800,
      returnTauSec: 0.4,
      centerSnapEpsilonDeg: 0.05,
    });

    // Đưa ánh nhìn lệch sang phải + ngước lên rõ rệt
    let ts = 0;
    for (let i = 0; i < 12; i++) {
      ts += 100;
      filter.update({ isDetected: true, centerX: 0.2, centerY: 0.25, confidence: 0.95 }, ts);
    }
    const locked = filter.getOutput();
    expect(locked.state).toBe('tracking');
    expect(locked.yawDeg).toBeGreaterThan(15);
    expect(locked.pitchDeg).toBeGreaterThan(10);

    // Mất mặt 600 ms (< holdDurationMs 800 ms): phải giữ nguyên góc nhìn cuối ở trạng thái 'holding'
    for (let i = 0; i < 6; i++) {
      ts += 100;
      const held = filter.update({ isDetected: false }, ts);
      expect(held.state).toBe('holding');
      expect(held.yawDeg).toBeCloseTo(locked.yawDeg, 6);
      expect(held.pitchDeg).toBeCloseTo(locked.pitchDeg, 6);
      expect(held.isFaceActive).toBe(false);
    }

    // Mất mặt vượt 800 ms (tại +900 ms): chuyển sang 'returning' và giảm đơn điệu về 0
    ts += 300;
    const returning1 = filter.update({ isDetected: false }, ts);
    expect(returning1.state).toBe('returning');
    expect(returning1.yawDeg).toBeLessThan(locked.yawDeg);
    expect(returning1.yawDeg).toBeGreaterThan(0);

    // Tiếp tục mất mặt đủ lâu (~4 s): chốt sạch về (0, 0) với state = 'centered'
    let prevDist = Math.hypot(returning1.yawDeg, returning1.pitchDeg);
    for (let i = 0; i < 40; i++) {
      ts += 100;
      const out = filter.update({ isDetected: false }, ts);
      const dist = Math.hypot(out.yawDeg, out.pitchDeg);
      expect(dist).toBeLessThanOrEqual(prevDist + 1e-9);
      prevDist = dist;
    }
    const finalOut = filter.getOutput();
    expect(finalOut.state).toBe('centered');
    expect(finalOut.yawDeg).toBe(0);
    expect(finalOut.pitchDeg).toBe(0);
    expect(finalOut.normalizedX).toBe(0);
    expect(finalOut.normalizedY).toBe(0);

    // Reset đưa mọi trạng thái về ban đầu
    filter.reset();
    expect(filter.getOutput()).toEqual({
      state: 'centered',
      yawDeg: 0,
      pitchDeg: 0,
      normalizedX: 0,
      normalizedY: 0,
      lostElapsedMs: 0,
      isFaceActive: false,
    });
  });

  it('kiến trúc sạch: cupGazeFilter.ts là TS thuần, không import Vue/MediaPipe/gateway/5 tệp avatar và chưa nối cup.html', () => {
    const filterSrc = readFileSync(
      resolve(__dirname, '../../src/cup/cupGazeFilter.ts'),
      'utf8'
    );
    expect(filterSrc).not.toMatch(/^\s*import\b/m);

    const cupAppSrc = readFileSync(
      resolve(__dirname, '../../src/cup/CupApp.vue'),
      'utf8'
    );
    expect(cupAppSrc).not.toContain('cupGazeFilter');
  });
});
