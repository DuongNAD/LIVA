import { describe, expect, it } from 'vitest';
import {
  BASE_SHADOW_OPACITY,
  FOOT_MARGIN_METERS,
  RADIAL_SHADOW_STOPS,
  SHADOW_DEPTH_RATIO,
  SHADOW_GROUND_EPSILON,
  computeContactShadow,
} from '../../src/utils/contactShadow';

describe('computeContactShadow', () => {
  it('projects the midpoint of both feet to the ground plane with elliptical aspect', () => {
    const res = computeContactShadow({
      leftFoot: { x: -0.25, y: 0.08, z: 0.1 },
      rightFoot: { x: 0.15, y: 0.08, z: -0.1 },
      groundY: -1.4,
      height: 0,
      scale: 1,
    });

    const expectedSpan = Math.hypot(0.15 - -0.25, -0.1 - 0.1);
    const expectedWidth = expectedSpan + FOOT_MARGIN_METERS;
    expect(res.center.x).toBeCloseTo(-0.05, 6);
    expect(res.center.y).toBeCloseTo(-1.4 + SHADOW_GROUND_EPSILON, 6);
    expect(res.center.z).toBeCloseTo(0, 6);
    expect(res.width).toBeCloseTo(expectedWidth, 6);
    expect(res.depth).toBeCloseTo(expectedWidth * SHADOW_DEPTH_RATIO, 6);
    expect(res.radiusX).toBeCloseTo(res.width * 0.5, 6);
    expect(res.radiusZ).toBeCloseTo(res.depth * 0.5, 6);
    expect(res.opacity).toBeCloseTo(BASE_SHADOW_OPACITY, 6);
    expect(res.opacity).toBeGreaterThanOrEqual(0.35);
    expect(RADIAL_SHADOW_STOPS[0][1]).toBe('rgba(0, 0, 0, 1)');
  });

  it('shrinks and fades the shadow at 0.3m height (0.7x radius, 0.5x opacity) and recovers on landing', () => {
    const footInput = {
      leftFoot: { x: -0.1, y: 0.05, z: 0 },
      rightFoot: { x: 0.1, y: 0.05, z: 0 },
      groundY: -1.0,
      scale: 1,
    };
    const standing = computeContactShadow({ ...footInput, height: 0 });
    const jumpApex = computeContactShadow({ ...footInput, height: 0.3 });
    const landed = computeContactShadow({ ...footInput, height: 0 });

    expect(jumpApex.center.y).toBeCloseTo(standing.center.y, 6);
    expect(jumpApex.radiusX / standing.radiusX).toBeCloseTo(0.7, 6);
    expect(jumpApex.radiusZ / standing.radiusZ).toBeCloseTo(0.7, 6);
    expect(jumpApex.opacity / standing.opacity).toBeCloseTo(0.5, 6);
    expect(landed).toEqual(standing);
  });

  it('handles scale and clamps negative or non-finite height safely', () => {
    const neg = computeContactShadow({
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0, y: 0, z: 0 },
      groundY: 0,
      height: -0.5,
      scale: 2,
    });
    const zero = computeContactShadow({
      leftFoot: { x: 0, y: 0, z: 0 },
      rightFoot: { x: 0, y: 0, z: 0 },
      groundY: 0,
      height: 0,
      scale: 2,
    });
    expect(neg).toEqual(zero);
    expect(zero.width).toBeCloseTo(FOOT_MARGIN_METERS * 2, 6);
    expect(zero.opacity).toBeGreaterThanOrEqual(0.35);
  });
});
