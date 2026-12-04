/**
 * Tính toán hình elip bóng tiếp đất (contact shadow) cho avatar 3D.
 * Thuần toán học (không phụ thuộc Three.js / DOM) để test đơn vị trực tiếp.
 */

export const BASE_SHADOW_OPACITY = 0.48;
export const FOOT_MARGIN_METERS = 0.15;
export const SHADOW_DEPTH_RATIO = 0.5;
export const SHADOW_GROUND_EPSILON = 0.002;
export const SHADOW_REFERENCE_HEIGHT = 0.3;
export const SHADOW_HEIGHT_RADIUS_RATIO = 0.7;
export const SHADOW_HEIGHT_OPACITY_RATIO = 0.5;
export const MIN_SHADOW_RADIUS_FACTOR = 0.3;

export const RADIAL_SHADOW_STOPS = [
  [0, 'rgba(0, 0, 0, 1)'],
  [0.32, 'rgba(0, 0, 0, 0.62)'],
  [0.68, 'rgba(0, 0, 0, 0.18)'],
  [1, 'rgba(0, 0, 0, 0)'],
] as const;

export interface ContactShadowVec3 {
  x: number;
  y: number;
  z: number;
}

export interface ContactShadowInput {
  leftFoot: ContactShadowVec3;
  rightFoot: ContactShadowVec3;
  groundY: number;
  height?: number;
  scale?: number;
}

export interface ContactShadowTransform {
  center: ContactShadowVec3;
  radiusX: number;
  radiusZ: number;
  width: number;
  depth: number;
  opacity: number;
}

/**
 * Chiếu trung điểm hai bàn chân xuống mặt phẳng đất và co giãn/làm mờ elip theo khoảng cách chân
 * cũng như độ cao nhảy để nhân vật bám nền trên mọi góc nhìn ngang.
 */
export function computeContactShadow(input: ContactShadowInput): ContactShadowTransform {
  const safeScale =
    typeof input.scale === 'number' && Number.isFinite(input.scale) && input.scale > 0
      ? input.scale
      : 1;
  const safeHeight =
    typeof input.height === 'number' && Number.isFinite(input.height) && input.height > 0
      ? input.height
      : 0;
  const safeGroundY = Number.isFinite(input.groundY) ? input.groundY : 0;

  const footSpan = Math.hypot(
    input.rightFoot.x - input.leftFoot.x,
    input.rightFoot.z - input.leftFoot.z,
  );
  const baseWidth = footSpan + FOOT_MARGIN_METERS * safeScale;
  const baseDepth = baseWidth * SHADOW_DEPTH_RATIO;

  const normalizedHeight = safeHeight / safeScale;
  const heightSteps = normalizedHeight / SHADOW_REFERENCE_HEIGHT;
  const radiusFactor = Math.max(
    MIN_SHADOW_RADIUS_FACTOR,
    Math.pow(SHADOW_HEIGHT_RADIUS_RATIO, heightSteps),
  );
  const opacityFactor = Math.pow(SHADOW_HEIGHT_OPACITY_RATIO, heightSteps);

  const width = baseWidth * radiusFactor;
  const depth = baseDepth * radiusFactor;

  return {
    center: {
      x: (input.leftFoot.x + input.rightFoot.x) * 0.5,
      y: safeGroundY + SHADOW_GROUND_EPSILON,
      z: (input.leftFoot.z + input.rightFoot.z) * 0.5,
    },
    radiusX: width * 0.5,
    radiusZ: depth * 0.5,
    width,
    depth,
    opacity: BASE_SHADOW_OPACITY * opacityFactor,
  };
}
