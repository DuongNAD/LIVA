/**
 * OpenSimplex 2D Noise — Shared Module
 * =======================================
 * Inline, zero-dependency implementation of 2D OpenSimplex noise
 * (thuật toán gốc của Kurt Spencer, 2014, phát hành public domain).
 * Gradient noise, liên tục, không lặp; đầu ra nằm trong [-1, 1].
 * Used by: use3DModel.ts và avatarWorker.ts (micro-sway của đầu).
 * `avatarWorker.ts` giữ một bản chép giống hệt; kiểm thử ép hai bản cho cùng kết quả.
 *
 * Trước 12/12/2026 hàm này trộn phép xoay lưới của simplex Gustavson với cách
 * chia tam giác của OpenSimplex, bỏ mất đỉnh phụ và chia cho 6 thay vì 47:
 * đầu ra nhảy gián đoạn tới ~4,6 và đạt ~±14, làm đầu nhân vật trôi tới ~±5°.
 */
/** Hằng "stretch" của OpenSimplex 2D: (1/√3 − 1) / 2 ≈ −0,211. */
export const STRETCH_2D = (1 / Math.sqrt(3) - 1) / 2;
/** Hằng "squish" của OpenSimplex 2D: (√3 − 1) / 2 ≈ 0,366. */
export const SQUISH_2D = (Math.sqrt(3) - 1) / 2;
/** Hằng chuẩn hoá của OpenSimplex 2D, đưa đầu ra về khoảng [-1, 1]. */
export const NORM_2D = 47;

export const GRADIENTS_2D = [
  5, 2, 2, 5, -5, 2, -2, 5,
  5, -2, 2, -5, -5, -2, -2, -5,
];

export function buildPerm(seed: number): Int16Array {
  const perm = new Int16Array(256);
  const source = new Int16Array(256);
  for (let i = 0; i < 256; i++) source[i] = i;
  seed = Math.trunc(seed * 6364136223 + 1442695040);
  for (let i = 255; i >= 0; i--) {
    seed = (seed * 25214903917 + 11) & 0xffffffffffff;
    let r = ((seed + 31) % (i + 1));
    if (r < 0) r += i + 1;
    perm[i] = source[r];
    source[r] = source[i];
  }
  return perm;
}

export const PERM = buildPerm(42);

export function extrapolate(xsb: number, ysb: number, dx: number, dy: number): number {
  const index = (PERM[(PERM[xsb & 0xff] + ysb) & 0xff] % 8) * 2;
  return GRADIENTS_2D[index] * dx + GRADIENTS_2D[index + 1] * dy;
}

export function simplex2D(x: number, y: number): number {
  // Đặt toạ độ vào lưới hình thoi (stretch), lấy gốc ô.
  const stretchOffset = (x + y) * STRETCH_2D;
  const xs = x + stretchOffset;
  const ys = y + stretchOffset;
  let xsb = Math.floor(xs);
  let ysb = Math.floor(ys);
  const squishOffset = (xsb + ysb) * SQUISH_2D;
  const xins = xs - xsb;
  const yins = ys - ysb;
  const inSum = xins + yins;
  let dx0 = x - (xsb + squishOffset);
  let dy0 = y - (ysb + squishOffset);

  let dxExt: number;
  let dyExt: number;
  let xsvExt: number;
  let ysvExt: number;
  let value = 0;

  // Contribution (1,0)
  const dx1 = dx0 - 1 - SQUISH_2D;
  const dy1 = dy0 - SQUISH_2D;
  let attn1 = 2 - dx1 * dx1 - dy1 * dy1;
  if (attn1 > 0) {
    attn1 *= attn1;
    value += attn1 * attn1 * extrapolate(xsb + 1, ysb, dx1, dy1);
  }

  // Contribution (0,1)
  const dx2 = dx0 - SQUISH_2D;
  const dy2 = dy0 - 1 - SQUISH_2D;
  let attn2 = 2 - dx2 * dx2 - dy2 * dy2;
  if (attn2 > 0) {
    attn2 *= attn2;
    value += attn2 * attn2 * extrapolate(xsb, ysb + 1, dx2, dy2);
  }

  if (inSum <= 1) {
    // Trong tam giác có đỉnh (0,0).
    const zins = 1 - inSum;
    if (zins > xins || zins > yins) {
      // (0,0) là một trong hai đỉnh gần nhất: đỉnh phụ nằm ngoài ô.
      if (xins > yins) {
        xsvExt = xsb + 1;
        ysvExt = ysb - 1;
        dxExt = dx0 - 1;
        dyExt = dy0 + 1;
      } else {
        xsvExt = xsb - 1;
        ysvExt = ysb + 1;
        dxExt = dx0 + 1;
        dyExt = dy0 - 1;
      }
    } else {
      // (1,0) và (0,1) là hai đỉnh gần nhất: đỉnh phụ là (1,1).
      xsvExt = xsb + 1;
      ysvExt = ysb + 1;
      dxExt = dx0 - 1 - 2 * SQUISH_2D;
      dyExt = dy0 - 1 - 2 * SQUISH_2D;
    }
  } else {
    // Trong tam giác có đỉnh (1,1).
    const zins = 2 - inSum;
    if (zins < xins || zins < yins) {
      // (1,1) là một trong hai đỉnh gần nhất: đỉnh phụ là (2,0) hoặc (0,2).
      if (xins > yins) {
        xsvExt = xsb + 2;
        ysvExt = ysb;
        dxExt = dx0 - 2 - 2 * SQUISH_2D;
        dyExt = dy0 - 2 * SQUISH_2D;
      } else {
        xsvExt = xsb;
        ysvExt = ysb + 2;
        dxExt = dx0 - 2 * SQUISH_2D;
        dyExt = dy0 - 2 - 2 * SQUISH_2D;
      }
    } else {
      // (1,0) và (0,1) là hai đỉnh gần nhất: đỉnh phụ là (0,0).
      dxExt = dx0;
      dyExt = dy0;
      xsvExt = xsb;
      ysvExt = ysb;
    }
    xsb += 1;
    ysb += 1;
    dx0 = dx0 - 1 - 2 * SQUISH_2D;
    dy0 = dy0 - 1 - 2 * SQUISH_2D;
  }

  // Contribution (0,0) hoặc (1,1)
  let attn0 = 2 - dx0 * dx0 - dy0 * dy0;
  if (attn0 > 0) {
    attn0 *= attn0;
    value += attn0 * attn0 * extrapolate(xsb, ysb, dx0, dy0);
  }

  // Đỉnh phụ
  let attnExt = 2 - dxExt * dxExt - dyExt * dyExt;
  if (attnExt > 0) {
    attnExt *= attnExt;
    value += attnExt * attnExt * extrapolate(xsvExt, ysvExt, dxExt, dyExt);
  }

  return value / NORM_2D;
}
