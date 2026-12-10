import "@fontsource-variable/inter";
import "./style.css";
import { API_RELEASES } from "./config";
import { changelog, pickDownload, type GhRelease } from "./releases";
import { initPlayer } from "./player";
import { startHeroWave } from "./wave";

const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)").matches;

startHeroWave(document.querySelector<HTMLCanvasElement>(".hero-wave")!, reducedMotion);
initPlayer();
initCopyButtons();
void loadReleases();

/** "Copy" buttons next to commands: copy the text, say so for a moment (and to screen readers). */
function initCopyButtons(): void {
  for (const btn of document.querySelectorAll<HTMLButtonElement>("[data-copy-target]")) {
    btn.setAttribute("aria-live", "polite");
    btn.addEventListener("click", async () => {
      const text =
        document
          .getElementById(btn.dataset.copyTarget!)
          ?.textContent?.replace(/\s+/g, " ")
          .trim() ?? "";
      let ok = false;
      try {
        await navigator.clipboard.writeText(text);
        ok = true;
      } catch {
        // No clipboard permission (or an old browser): select the text so Ctrl+C works.
        const code = document.getElementById(btn.dataset.copyTarget!);
        if (code) getSelection()?.selectAllChildren(code);
      }
      btn.textContent = ok ? "Copied" : "Press Ctrl+C";
      setTimeout(() => (btn.textContent = "Copy"), 2000);
    });
  }
}

/**
 * One request to the GitHub API resolves the download button to the newest Resona.exe and fills
 * the changelog. Without it (offline, rate-limited, no release yet) the button keeps its static
 * link to the Releases page.
 */
async function loadReleases(): Promise<void> {
  const releases = await fetchReleases();
  if (!releases) return;
  const dl = pickDownload(releases);
  if (dl) {
    const a = document.getElementById("download") as HTMLAnchorElement;
    a.href = dl.url;
    a.querySelector("span")!.textContent = `Download for Windows`;
    const meta = document.getElementById("download-meta")!;
    const size = dl.sizeMb ? ` · ${dl.sizeMb} MB` : "";
    meta.firstChild!.textContent = `Version ${dl.version} · x64 ${dl.label.toLowerCase()}${size} · needs the free `;
  }
  const entries = changelog(releases);
  if (entries.length === 0) return;
  const list = document.getElementById("changelog-list")!;
  list.replaceChildren(
    ...entries.map((e) => {
      const art = document.createElement("article");
      art.className = "release";
      const h = document.createElement("h3");
      const link = document.createElement("a");
      link.href = e.url;
      link.textContent = e.title;
      h.append(link);
      if (e.date) {
        const t = document.createElement("time");
        t.dateTime = e.date;
        t.textContent = e.date;
        h.append(" ", t);
      }
      art.append(h);
      if (e.items.length) {
        const ul = document.createElement("ul");
        for (const item of e.items) {
          const li = document.createElement("li");
          li.textContent = item;
          ul.append(li);
        }
        art.append(ul);
      }
      return art;
    }),
  );
}

const CACHE_KEY = "resona.releases.v1";
const CACHE_MS = 60 * 60 * 1000;

/** The release list, cached for an hour (the unauthenticated API allows 60 requests/hour/IP). */
async function fetchReleases(): Promise<GhRelease[] | null> {
  try {
    const hit = JSON.parse(localStorage.getItem(CACHE_KEY) ?? "null") as {
      at: number;
      data: GhRelease[];
    } | null;
    if (hit && Date.now() - hit.at < CACHE_MS) return hit.data;
  } catch {
    // Storage unavailable or corrupt: fall through to the network.
  }
  try {
    const res = await fetch(API_RELEASES, { headers: { Accept: "application/vnd.github+json" } });
    if (!res.ok) return null;
    const data = (await res.json()) as GhRelease[];
    try {
      localStorage.setItem(CACHE_KEY, JSON.stringify({ at: Date.now(), data }));
    } catch {
      // Private mode or quota: caching is optional.
    }
    return data;
  } catch {
    return null;
  }
}
