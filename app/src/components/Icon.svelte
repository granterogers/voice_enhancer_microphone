<script lang="ts" module>
  // Simple 24×24 line icons (1.75 px stroke), drawn for Resona.
  export const ICONS = {
    mic: "M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3Z M19 11a7 7 0 0 1-14 0 M12 18v3",
    "mic-off":
      "M15 9.3V6a3 3 0 0 0-5.6-1.5 M9 9v3a3 3 0 0 0 4.9 2.3 M19 11a7 7 0 0 1-1.2 3.9 M5 11a7 7 0 0 0 10.6 6 M12 18v3 M3 3l18 18",
    settings: "M4 7h10 M18 7h2 M16 5v4 M4 17h4 M12 17h8 M10 15v4 M4 12h2 M10 12h10 M8 10v4",
    close: "M6 6l12 12 M18 6L6 18",
    check: "M5 12.5l4.5 4.5L19 7",
    play: "M8 5.5v13l11-6.5-11-6.5Z",
    stop: "M7 7h10v10H7Z",
    record: "M12 7a5 5 0 1 0 0 10a5 5 0 0 0 0-10Z",
    headphones:
      "M4 15v-3a8 8 0 0 1 16 0v3 M4 15h3v5H5a1 1 0 0 1-1-1v-4Z M20 15h-3v5h2a1 1 0 0 0 1-1v-4Z",
    alert: "M12 4l9 16H3L12 4Z M12 10v4.5 M12 17.5v.1",
    info: "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18Z M12 11v5 M12 7.5v.1",
    wifi: "M2.5 9a14 14 0 0 1 19 0 M5.5 12.5a9.5 9.5 0 0 1 13 0 M8.8 16a5 5 0 0 1 6.4 0 M12 19.5v.1",
    sparkle:
      "M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8L12 3Z M19 16l.7 2.3L22 19l-2.3.7L19 22l-.7-2.3L16 19l2.3-.7L19 16Z",
    target: "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18Z M12 8a4 4 0 1 0 0 8a4 4 0 0 0 0-8Z M12 11.5v1",
    compare: "M12 3v18 M5 8l-2 4 2 4 M19 8l2 4-2 4 M8 12H3 M21 12h-5",
    panel: "M4 5h16v14H4Z M14 5v14",
    plus: "M12 5v14 M5 12h14",
    trash: "M4 7h16 M9 7V4h6v3 M6 7l1 13h10l1-13",
    download: "M12 4v11 M7 10l5 5 5-5 M5 20h14",
    chevron: "M9 6l6 6-6 6",
    ear: "M7 10a5 5 0 0 1 10 0c0 3-3 4-3 7a3 3 0 0 1-5.5 1.5 M10 10a2 2 0 0 1 4 0",
    speaker: "M4 9.5h3.5L12 6v12l-4.5-3.5H4Z M15.5 9.5a3.5 3.5 0 0 1 0 5 M18 7a7 7 0 0 1 0 10",
    "speaker-off": "M4 9.5h3.5L12 6v12l-4.5-3.5H4Z M16 10l5 5 M21 10l-5 5",
    external: "M14 4h6v6 M20 4l-9 9 M18 14v5H5V6h5",
    home: "M4 11l8-7 8 7 M6 9.5V20h12V9.5 M10 20v-5h4v5",
    cup: "M5 9h11v5a5 5 0 0 1-5 5h-1a5 5 0 0 1-5-5V9Z M16 10.5h1.5a2.5 2.5 0 0 1 0 5H15.5 M8.5 3.5c-.6.8.6 1.7 0 2.5 M12 3.5c-.6.8.6 1.7 0 2.5",
    laptop: "M5 6h14v9H5Z M3 18.5h18 M9 9.5a3 3 0 0 1 0 2.5 M12 8.5a5 5 0 0 1 0 4.5",
    headset:
      "M4 14v-2a8 8 0 0 1 16 0v2 M4 14h3v5H5a1 1 0 0 1-1-1v-4Z M20 14h-3v5h2a1 1 0 0 0 1-1v-4Z M17 19c0 1.5-1.5 2.5-4 2.5",
    waves: "M3 12h2.5l2-5 3 10 3-14 3 12 2-6 1 3H21",
    flame:
      "M12 3c3 4 6 6.5 6 11a6 6 0 0 1-12 0c0-3 1.5-5 3-7 .6 1.8 1.4 3 2.8 3.8C12.2 8 11.2 5.5 12 3Z",
    expert: "M4 21v-6 M4 11V3 M12 21v-9 M12 8V3 M20 21v-4 M20 13V3 M2 15h4 M10 8h4 M18 17h4",
  } as const;
  export type IconName = keyof typeof ICONS;
</script>

<script lang="ts">
  let { name, size = 20, label }: { name: IconName; size?: number; label?: string } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.75"
  stroke-linecap="round"
  stroke-linejoin="round"
  role={label ? "img" : undefined}
  aria-label={label}
  aria-hidden={label ? undefined : "true"}
>
  <path d={ICONS[name]} />
</svg>
