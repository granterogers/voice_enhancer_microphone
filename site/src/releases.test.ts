import { describe, expect, it } from "vitest";
import { bullets, changelog, pickDownload, type GhRelease } from "./releases";

const rel = (over: Partial<GhRelease>): GhRelease => ({
  tag_name: "v0.1.0",
  name: "Resona 0.1.0",
  html_url: "https://example.invalid/r",
  published_at: "2026-12-09T10:00:00Z",
  body: null,
  draft: false,
  prerelease: false,
  assets: [],
  ...over,
});

describe("pickDownload", () => {
  it("offers Resona-Setup.exe when the release has it", () => {
    const d = pickDownload([
      rel({ tag_name: "v0.1.3", assets: [asset("Resona.exe"), asset("Resona-Setup.exe")] }),
    ]);
    expect(d?.version).toBe("0.1.3");
    expect(d?.url).toMatch(/\/Resona-Setup\.exe$/);
    expect(d?.label).toBe("Installer");
  });
  it("offers Resona.exe from the newest published release", () => {
    const d = pickDownload([
      rel({ tag_name: "v0.3.0", draft: true, assets: [asset("Resona.exe")] }),
      rel({ tag_name: "v0.2.0-rc1", prerelease: true, assets: [asset("Resona.exe")] }),
      rel({ tag_name: "v0.2.0", assets: [asset("notes.txt"), asset("Resona.exe")] }),
      rel({ tag_name: "v0.1.0", assets: [asset("Resona_0.1.0_x64-setup.exe")] }),
    ]);
    expect(d?.version).toBe("0.2.0");
    expect(d?.url).toMatch(/\/Resona\.exe$/);
    expect(d?.label).toBe("Single-file app");
  });
  it("falls back to an older release's installer, then to null", () => {
    const d = pickDownload([
      rel({ assets: [asset("Resona_0.1.0_x64_en-US.msi"), asset("Resona_0.1.0_x64-setup.exe")] }),
    ]);
    expect(d?.url).toMatch(/setup\.exe$/);
    expect(d?.label).toBe("Installer (.exe)");
    expect(pickDownload([rel({ assets: [asset("x.msi")] })])?.label).toMatch(/msi/);
    expect(pickDownload([rel({ assets: [asset("SHA256SUMS.txt")] })])).toBeNull();
    expect(pickDownload([])).toBeNull();
  });
});

describe("changelog", () => {
  it("keeps bullet lines and flattens markdown", () => {
    expect(
      bullets(
        "## Features\n- **gate**: talker-relative [docs](x)\n* fix `meter` by @bob in #3\ntext",
      ),
    ).toEqual(["gate: talker-relative docs", "fix meter"]);
    const c = changelog([rel({ body: "- one" }), rel({ draft: true })]);
    expect(c).toHaveLength(1);
    expect(c[0]).toMatchObject({ version: "v0.1.0", date: "2026-12-09", items: ["one"] });
  });
});

function asset(name: string) {
  return { name, browser_download_url: `https://example.invalid/${name}`, size: 4_200_000 };
}
