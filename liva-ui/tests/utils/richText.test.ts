import { describe, expect, it } from "vitest";
import { readRichTextChannel, renderSafeRichText } from "../../src/utils/richText";

describe("renderSafeRichText", () => {
  it("escapes model-provided HTML and event handlers", () => {
    const rendered = renderSafeRichText(
      `<img src=x onerror="window.pwned=true"><script>alert(1)</script>`,
    );

    expect(rendered).not.toContain("<img");
    expect(rendered).not.toContain("<script");
    expect(rendered).not.toContain("onclick=");
    expect(rendered).toContain("&lt;img");
    expect(rendered).toContain("&lt;script&gt;");
  });

  it("preserves line breaks using generated markup only", () => {
    expect(renderSafeRichText("line 1\nline 2")).toBe("line 1<br/>line 2");
    expect(renderSafeRichText("line 1<br>line 2")).toBe("line 1<br/>line 2");
  });

  it("generates only whitelisted channel buttons without inline JavaScript", () => {
    const rendered = renderSafeRichText(
      "- 💬 Zalo\n- 📘 Messenger\n- 📧 Email\n<img src=x onerror=alert(1)>",
    );

    expect(rendered).toContain('data-liva-channel="Zalo"');
    expect(rendered).toContain('data-liva-channel="Messenger"');
    expect(rendered).toContain('data-liva-channel="Email"');
    expect(rendered).not.toContain("onclick=");
    expect(rendered).not.toContain("<img");
  });

  it("returns empty string for empty input and handles partial channel lists without buttons", () => {
    expect(renderSafeRichText("")).toBe("");
    const partial = renderSafeRichText("Dùng Zalo hoặc Email & 'quoted'");
    expect(partial).toBe("Dùng Zalo hoặc Email &amp; &#39;quoted&#39;");
    expect(partial).not.toContain("hitl-channel-btn");
  });

  it("appends hitl-channel-container when all three channels appear outside bullet list items", () => {
    const rendered = renderSafeRichText("Chọn Zalo, Messenger hoặc Email nhé");
    expect(rendered).toContain('class="hitl-container hitl-channel-container"');
    expect(rendered).toContain('data-liva-channel="Zalo"');
    expect(rendered).toContain('data-liva-channel="Messenger"');
    expect(rendered).toContain('data-liva-channel="Email"');
  });
});

describe("readRichTextChannel", () => {
  it("returns null for null, non-Element targets, elements without channel, or unknown channel values", () => {
    expect(readRichTextChannel(null)).toBeNull();
    expect(readRichTextChannel(document.createTextNode("Zalo"))).toBeNull();

    const plainDiv = document.createElement("div");
    expect(readRichTextChannel(plainDiv)).toBeNull();

    const unknownBtn = document.createElement("button");
    unknownBtn.dataset.livaChannel = "Telegram";
    expect(readRichTextChannel(unknownBtn)).toBeNull();
  });

  it("extracts whitelisted channel from button or nested child element", () => {
    const btn = document.createElement("button");
    btn.dataset.livaChannel = "Messenger";
    const span = document.createElement("span");
    span.textContent = "Messenger";
    btn.appendChild(span);

    expect(readRichTextChannel(btn)).toBe("Messenger");
    expect(readRichTextChannel(span)).toBe("Messenger");
  });
});
