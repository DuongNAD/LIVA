import { describe, it, expect } from "vitest";
import { buildPerm, extrapolate, simplex2D } from "../../src/utils/openSimplexNoise";

describe("openSimplexNoise", () => {
  describe("buildPerm", () => {
    it("should generate a permutation array of length 256", () => {
      const perm = buildPerm(42);
      expect(perm).toBeInstanceOf(Int16Array);
      expect(perm.length).toBe(256);
    });

    it("should generate deterministic results for the same seed", () => {
      const perm1 = buildPerm(100);
      const perm2 = buildPerm(100);
      expect(perm1).toEqual(perm2);
    });

    it("should handle negative/different seed calculations correctly", () => {
      const perm = buildPerm(-12345);
      expect(perm.length).toBe(256);
    });
  });

  describe("extrapolate", () => {
    it("should calculate extrapolate values correctly", () => {
      const val = extrapolate(0, 0, 0.5, 0.5);
      expect(typeof val).toBe("number");
    });
  });

  describe("simplex2D", () => {
    it("should return a number", () => {
      const val = simplex2D(0.5, 0.5);
      expect(typeof val).toBe("number");
    });

    it("should return consistent values for same inputs", () => {
      const val1 = simplex2D(1.2, 3.4);
      const val2 = simplex2D(1.2, 3.4);
      expect(val1).toBe(val2);
    });

    it("should handle xins + yins <= 1 condition", () => {
      const val = simplex2D(0.1, 0.1);
      expect(typeof val).toBe("number");
    });

    it("should handle xins + yins > 1 condition", () => {
      const val = simplex2D(0.8, 0.8);
      expect(typeof val).toBe("number");
    });

    it("should return finite values", () => {
      for (let x = -2; x <= 2; x += 0.4) {
        for (let y = -2; y <= 2; y += 0.4) {
          const val = simplex2D(x, y);
          expect(Number.isFinite(val)).toBe(true);
        }
      }
    });

    // Trước 12/12/2026 đầu ra đạt ~±14 (chia 6 thay vì 47), nên micro-sway của đầu
    // (hệ số 0,005 + 0,002 rad, thiết kế ~0,4°) thành trôi tới ~±5°.
    it("giữ đầu ra trong [-1, 1] và không suy biến", () => {
      let maxAbs = 0;
      for (let i = 0; i < 400; i++) {
        for (let j = 0; j < 400; j++) {
          const val = simplex2D(i * 0.0371 + 0.013, j * 0.0293 + 0.007);
          maxAbs = Math.max(maxAbs, Math.abs(val));
        }
      }
      expect(maxAbs).toBeLessThanOrEqual(1);
      expect(maxAbs).toBeGreaterThan(0.5);
    });

    // Trước 12/12/2026 hàm bỏ mất đỉnh phụ và trộn phép xoay lưới của simplex Gustavson
    // với cách chia tam giác của OpenSimplex, nên nhảy tới ~0,77 giữa hai điểm sát nhau:
    // đầu nhân vật giật ~1,3°. Đi theo đúng bốn đường mà micro-sway của đầu dùng.
    it("liên tục dọc các đường mà micro-sway của đầu dùng", () => {
      const step = 1e-3;
      const paths: Array<[number, number, number, number]> = [
        [1, 0, 0, 0],
        [1, 0, 0, 1.7],
        [0, 1, 0, 0],
        [0, 1, 2.3, 0],
      ];
      let maxJump = 0;
      for (const [ax, ay, bx, by] of paths) {
        let prev = simplex2D(bx, by);
        for (let s = step; s < 100; s += step) {
          const val = simplex2D(bx + ax * s, by + ay * s);
          maxJump = Math.max(maxJump, Math.abs(val - prev));
          prev = val;
        }
      }
      // Độ dốc lớn nhất đo được ~2,3 mỗi đơn vị, tức ~0,0023 mỗi bước 1e-3.
      expect(maxJump).toBeLessThan(0.01);
    });
  });
});
