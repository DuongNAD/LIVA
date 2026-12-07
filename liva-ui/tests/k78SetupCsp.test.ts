import { describe, it, expect } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';

const PUBLIC_DIR = path.resolve(__dirname, '../public');
const SETUP_HTML_PATH = path.join(PUBLIC_DIR, 'setup.html');
const SETUP_CSS_PATH = path.join(PUBLIC_DIR, 'setup.css');

describe('K78 — setup.html tuân thủ CSP style-src self (không inline style/script)', () => {
  const html = fs.readFileSync(SETUP_HTML_PATH, 'utf8');
  const css = fs.readFileSync(SETUP_CSS_PATH, 'utf8');

  it('không chứa thẻ <style>, thuộc tính style=, hoặc <script> nội tuyến trong setup.html', () => {
    expect(html).not.toMatch(/<style(?:\s|>)/i);
    expect(html).not.toMatch(/\sstyle\s*=/i);
    expect(html).not.toMatch(/<script(?![^>]*\bsrc\s*=)[^>]*>/i);
    expect(html).toContain('<link rel="stylesheet" href="./setup.css" />');
    expect(html).toContain('<script src="./setup.js"></script>');
  });

  it('chuyển toàn bộ lớp giao diện chọn gói mô hình K36 sang setup.css', () => {
    expect(html).toContain('class="profiles" id="profile-fieldset"');
    expect(html).toContain('class="trangthai profiles-legend"');

    for (const selector of [
      '.profiles',
      '.profiles-legend',
      '.profile-opt',
      '.profile-opt:has(input:checked)',
      '.profile-opt input',
      '.profile-meta',
      '.profile-title',
      '.profile-size',
      '.canhbao-dia',
      'button.huy',
    ]) {
      expect(css, `Thiếu bộ chọn ${selector} trong setup.css`).toContain(selector);
    }

    // Bảo đảm hai thuộc tính từng đặt inline ở fieldset/legend đã nằm đúng trong setup.css
    expect(css).toMatch(/\.profiles\s*\{[^}]*border:\s*0;[^}]*padding:\s*0;/s);
    expect(css).toMatch(/\.profiles-legend\s*\{[^}]*margin-bottom:\s*6px;/s);
  });
});
