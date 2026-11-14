import { describe, expect, it } from "vitest";
import { changePercent, dirOf, formatBytes, stemOf } from "./format";
import { allDicts, keysOf, translate } from "../i18n";

describe("format", () => {
  it("shows sizes", () => {
    expect(formatBytes(512, "en")).toBe("512 B");
    expect(formatBytes(4.2 * 1024 * 1024, "en")).toBe("4.2 MB");
    expect(formatBytes(680 * 1024, "tr")).toBe("680 KB");
    expect(formatBytes(1536, "tr")).toBe("1,5 KB");
  });

  it("shows the change", () => {
    expect(changePercent(4200, 680)).toBe("−84%");
    expect(changePercent(100, 112)).toBe("+12%");
    expect(changePercent(0, 5)).toBeNull();
  });

  it("splits paths", () => {
    expect(stemOf("C:\\x\\logs.tar.gz")).toBe("logs");
    expect(stemOf("C:\\x\\photo.jpg")).toBe("photo");
    expect(dirOf("C:\\x\\photo.jpg")).toBe("C:\\x");
  });
});

describe("i18n", () => {
  it("has every Turkish string in English too", () => {
    expect(keysOf(allDicts.en).sort()).toEqual(keysOf(allDicts.tr).sort());
  });

  it("fills placeholders", () => {
    expect(translate("en", "footer.summary", { ok: 2, total: 3 })).toBe("2/3 files ready");
    expect(translate("tr", "no.such.key")).toBe("no.such.key");
  });
});
