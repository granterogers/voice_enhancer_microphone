/** The subset of the GitHub "list releases" response the site uses. */
export interface GhAsset {
  name: string;
  browser_download_url: string;
  size: number;
}
export interface GhRelease {
  tag_name: string;
  name: string | null;
  html_url: string;
  published_at: string | null;
  body: string | null;
  draft: boolean;
  prerelease: boolean;
  assets: GhAsset[];
}

export interface Download {
  url: string;
  label: string;
  version: string;
  sizeMb: number | null;
}

/** Published (non-draft, non-prerelease) releases, newest first as the API returns them. */
export function published(releases: GhRelease[]): GhRelease[] {
  return releases.filter((r) => !r.draft && !r.prerelease);
}

/**
 * The file to offer from the newest published release: `Resona-Setup.exe` (0.1.3+), else the
 * single-file `Resona.exe` (0.1.1–0.1.2), else an older release's installer .exe, then an .msi.
 * `null` when no release has anything to download yet.
 */
export function pickDownload(releases: GhRelease[]): Download | null {
  for (const r of published(releases)) {
    const setup = r.assets.find((a) => /^resona-setup\.exe$/i.test(a.name));
    const app = r.assets.find((a) => /^resona\.exe$/i.test(a.name));
    const exe = r.assets.find((a) => /\.exe$/i.test(a.name));
    const msi = r.assets.find((a) => /\.msi$/i.test(a.name));
    const asset = setup ?? app ?? exe ?? msi;
    if (asset) {
      return {
        url: asset.browser_download_url,
        label: setup
          ? "Installer"
          : app
            ? "Single-file app"
            : exe
              ? "Installer (.exe)"
              : "Installer (.msi)",
        version: r.tag_name.replace(/^v/, ""),
        sizeMb: asset.size > 0 ? Math.round((asset.size / 1048576) * 10) / 10 : null,
      };
    }
  }
  return null;
}

export interface ChangelogEntry {
  version: string;
  title: string;
  date: string | null;
  url: string;
  items: string[];
}

/** Bullet lines of a release body ("- x" / "* x"), with Markdown links and emphasis flattened. */
export function bullets(body: string | null, max = 8): string[] {
  if (!body) return [];
  const out: string[] = [];
  for (const raw of body.split(/\r?\n/)) {
    const m = /^\s*[-*]\s+(.*)$/.exec(raw);
    if (!m) continue;
    const text = m[1]
      .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
      .replace(/[*_`]/g, "")
      .replace(/\s+by @[\w-]+ in .*$/, "")
      .trim();
    if (text) out.push(text);
    if (out.length >= max) break;
  }
  return out;
}

export function changelog(releases: GhRelease[], max = 5): ChangelogEntry[] {
  return published(releases)
    .slice(0, max)
    .map((r) => ({
      version: r.tag_name,
      title: r.name?.trim() || r.tag_name,
      date: r.published_at ? r.published_at.slice(0, 10) : null,
      url: r.html_url,
      items: bullets(r.body),
    }));
}
