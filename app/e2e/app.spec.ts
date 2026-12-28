import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

const SHOTS = "screenshots";

async function axe(page: Page, label: string) {
  const r = await new AxeBuilder({
    page: page as unknown as ConstructorParameters<typeof AxeBuilder>[0]["page"],
  })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  const v = r.violations.map(
    (x) => `${x.id}: ${x.nodes.map((n) => n.target.join(" ")).join(", ")}`,
  );
  expect(v, `axe violations in ${label}`).toEqual([]);
}

/** The top of the main screen (the device card below has its own mute buttons). */
const hero = (page: Page) => page.getByRole("region", { name: "Microphone status" });

async function ready(page: Page, query = "") {
  await page.goto(`/${query}`);
  await expect(
    page.getByRole("button", { name: "Settings" }).or(page.locator("main.onb")),
  ).toBeVisible();
}

test.describe("simple view", () => {
  for (const state of ["open", "ducked", "muted", "manual_mute", "bypassed"]) {
    test(`state ${state} is labelled, accessible and captured`, async ({ page }) => {
      await ready(page, `?state=${state}`);
      const label = {
        open: "Live",
        ducked: "Listening…",
        muted: "Auto-muted",
        manual_mute: "Muted",
        bypassed: "Bypassed",
      }[state]!;
      await expect(page.locator(".state .label")).toHaveText(label);
      await axe(page, state);
      await page.screenshot({ path: `${SHOTS}/simple-${state}.png` });
    });
  }

  test("state, mute and both meters are visible without scrolling", async ({ page }) => {
    await ready(page, "?state=open");
    for (const el of [
      page.locator(".state .label"),
      hero(page).getByRole("button", { name: /^Mute/ }),
      page.getByRole("meter", { name: "Your mic level" }),
      page.getByRole("meter", { name: "What others hear level" }),
    ])
      await expect(el).toBeInViewport({ ratio: 1 });
  });

  test("mute button and Ctrl+Alt+M toggle manual mute", async ({ page }) => {
    await ready(page);
    const btn = hero(page).getByRole("button", { name: /^Mute/ });
    await btn.click();
    await expect(hero(page).getByRole("button", { name: /^Unmute/ })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.locator(".state .label")).toHaveText("Muted");
    await page.locator("body").press("Control+Alt+KeyM");
    await expect(hero(page).getByRole("button", { name: /^Mute/ })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
  });

  test("the main screen has no place picker, just the two sliders and Recalibrate", async ({
    page,
  }) => {
    await ready(page, "?state=open");
    await expect(page.getByText("Where are you?")).toHaveCount(0);
    await expect(page.getByRole("radio", { name: "Quiet room" })).toHaveCount(0);
    await expect(page.getByRole("slider", { name: "Background noise removal" })).toBeVisible();
    await expect(page.getByRole("slider", { name: "Voice warmth" })).toBeVisible();
    // Two sliders for the voice; the rest belong to the device card (mic and speaker volume).
    await expect(page.getByRole("region", { name: "Your voice" }).getByRole("slider")).toHaveCount(
      2,
    );
    await expect(page.getByRole("button", { name: "Recalibrate" })).toBeVisible();
  });

  test("Speaker mode left on with a headset offers to turn it off", async ({ page }) => {
    await ready(page, "?preset=speaker&mic=%7Bmic-2%7D");
    const banner = page.getByRole("status").filter({ hasText: "Speaker mode" });
    await expect(banner).toContainText("You're on a headset");
    await banner.getByRole("button", { name: "Turn it off" }).click();
    await expect(banner).toHaveCount(0);
  });

  test("hear yourself works from the main screen", async ({ page }) => {
    await ready(page, "?state=open");
    const listen = page.getByRole("switch", { name: "Listen to my voice" });
    await listen.click();
    await expect(listen).toHaveAttribute("aria-checked", "true");
    const when = page.getByRole("radiogroup", { name: "When to hear it" });
    await expect(when.getByRole("radio", { name: "Live" })).toHaveAttribute("aria-checked", "true");
    await when.getByRole("radio", { name: "3 s later" }).click();
    await expect(when.getByRole("radio", { name: "3 s later" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    // One big switch flips the effects off and on while listening: only the monitor changes;
    // the call keeps Resona (no bypass).
    const fx = page.getByRole("switch", { name: /Resona effects/ });
    await expect(fx).toHaveAttribute("aria-checked", "true");
    await fx.click();
    await expect(fx).toHaveAttribute("aria-checked", "false");
    await expect(page.getByText("your call still gets Resona")).toBeVisible();
    await axe(page, "main screen, effects off");
    await fx.click();
    await expect(fx).toHaveAttribute("aria-checked", "true");
    await expect(page.getByRole("switch", { name: "Bypass Resona on my call" })).toHaveAttribute(
      "aria-checked",
      "false",
    );
    await expect(page.getByText("Playing on Headphones (Jabra Evolve2 65)")).toBeVisible();
    await axe(page, "main screen, listening");
    await page.screenshot({ path: `${SHOTS}/simple-listening.png`, fullPage: true });
  });

  test("only my voice: on once learned, offers to learn it otherwise, and can be forgotten", async ({
    page,
  }) => {
    await ready(page, "?voice=other");
    const only = page.getByRole("switch", { name: "Only my voice" });
    await expect(only).toHaveAttribute("aria-checked", "true");
    await expect(page.getByText("Keeping another voice out of your call right now.")).toBeVisible();
    await only.click();
    await expect(only).toHaveAttribute("aria-checked", "false");
    await expect(page.getByText(/every voice the mic hears reaches your call/)).toBeVisible();
    await only.click();
    await expect(only).toHaveAttribute("aria-checked", "true");
    // Forget it in Settings: the switch then offers to learn it again (calibration).
    await page.getByRole("button", { name: "Settings" }).click();
    const set = page.getByRole("dialog", { name: "Settings" });
    await set.getByRole("button", { name: "Forget my voice" }).click();
    await expect(page.getByRole("status").filter({ hasText: "forgot your voice" })).toBeVisible();
    await expect(set.getByRole("button", { name: "Forget my voice" })).toBeDisabled();
    await page.keyboard.press("Escape");
    await expect(only).toHaveAttribute("aria-checked", "false");
    await expect(page.getByText(/so Resona learns how you sound/)).toBeVisible();
    await only.click();
    const cal = page.getByRole("dialog", { name: "Calibrate for this room" });
    await expect(cal).toBeVisible();
    // Calibrating teaches it.
    await expect(cal).toBeHidden({ timeout: 15000 });
    await expect(only).toHaveAttribute("aria-checked", "true");
  });

  test("a voice learned on another mic asks to learn it on this one", async ({ page }) => {
    await ready(page, "?voice=elsewhere");
    await expect(page.getByRole("switch", { name: "Only my voice" })).toHaveAttribute(
      "aria-checked",
      "false",
    );
    await expect(page.getByText(/knows your voice on another mic/)).toBeVisible();
    await axe(page, "only my voice, other mic");
  });

  test("bypassing Resona sends the raw mic to the call", async ({ page }) => {
    await ready(page);
    const ab = page.getByRole("switch", { name: "Bypass Resona on my call" });
    await ab.click();
    await expect(ab).toHaveAttribute("aria-checked", "true");
    await expect(page.locator(".state .label")).toHaveText("Bypassed");
  });

  test("VB-CABLE missing shows a banner", async ({ page }) => {
    await ready(page, "?cable=0&state=muted");
    await expect(page.getByRole("alert")).toContainText("VB-CABLE isn't installed");
    await axe(page, "cable banner");
    await page.screenshot({ path: `${SHOTS}/cable-missing.png` });
  });

  test("an installed update offers a restart; a found one a download", async ({ page }) => {
    await ready(page, "?update=0.9.0-ready");
    const banner = page.getByRole("status").filter({ hasText: "Resona 0.9.0" });
    await expect(banner).toContainText("is installed and starts next time");
    await expect(banner.getByRole("button", { name: "Restart now" })).toBeVisible();
    await axe(page, "update banner");
    await page.screenshot({ path: `${SHOTS}/update-ready.png` });
    await ready(page, "?update=0.9.0");
    await expect(
      page.getByRole("status").filter({ hasText: "Resona 0.9.0 is available" }),
    ).toBeVisible();
  });
});

test.describe("expert", () => {
  test.use({ viewport: { width: 920, height: 720 } });

  test("settings turns on the expert panel; presets offer save-as", async ({ page }) => {
    await ready(page, "?state=open");
    await expect(page.getByRole("complementary", { name: "Advanced controls" })).toHaveCount(0);
    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("switch", { name: "Show expert controls" }).click();
    await page.keyboard.press("Escape");
    const panel = page.getByRole("complementary", { name: "Advanced controls" });
    await expect(panel).toBeVisible();
    await axe(page, "expert");
    await page.screenshot({ path: `${SHOTS}/advanced.png` });

    const toggle = panel.getByRole("switch", { name: "High-pass filter" });
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-checked", "false");
    await panel.getByLabel("Model").selectOption("rnnoise");
    await expect(page.getByRole("radio", { name: "Quiet room" })).toContainText("•");

    // Every preset is a chip here, and an edited one can be saved.
    await expect(page.getByRole("radio", { name: "Studio" })).toBeVisible();
    await page.getByRole("button", { name: "Save as new…" }).click();
    const dlg = page.getByRole("dialog", { name: "Save preset" });
    await expect(dlg).toBeVisible();
    await axe(page, "save preset");
    await dlg.getByLabel("Name").fill("Kitchen");
    await dlg.getByRole("button", { name: "Save" }).click();
    await expect(page.getByRole("radio", { name: "Kitchen" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
  });
});

test.describe("dialogs", () => {
  test("settings: accessible, SSID rule add/remove, Escape closes", async ({ page }) => {
    await ready(page);
    await page.getByRole("button", { name: "Settings" }).click();
    const dlg = page.getByRole("dialog", { name: "Settings" });
    await expect(dlg).toBeVisible();
    await axe(page, "settings");
    await page.screenshot({ path: `${SHOTS}/settings.png` });
    await dlg.getByLabel("Network name").fill("Corner Café");
    await dlg.getByLabel("Preset", { exact: true }).selectOption("cafe");
    await dlg.getByRole("button", { name: "Add" }).click();
    await expect(dlg.getByText("Corner Café → Café")).toBeVisible();
    await dlg.getByRole("button", { name: "Remove rule for Corner Café" }).click();
    await expect(dlg.getByText("Corner Café → Café")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(dlg).toBeHidden();
  });

  test("recalibrate on the main screen opens calibration", async ({ page }) => {
    await ready(page);
    await page.getByRole("button", { name: "Recalibrate" }).click();
    await expect(page.getByRole("dialog", { name: "Calibrate for this room" })).toBeVisible();
  });

  test("calibration starts at once, waits for the voice and applies itself", async ({ page }) => {
    await ready(page);
    await page.getByRole("button", { name: "Recalibrate" }).click();
    const dlg = page.getByRole("dialog", { name: "Calibrate for this room" });
    // No Start button: it is already measuring, with the sentence on screen to read ahead.
    await expect(dlg.getByText(/Stay quiet…/)).toBeVisible();
    await expect(dlg.getByText(/The quick brown fox/)).toBeVisible();
    await expect(dlg.getByRole("button", { name: "Start" })).toHaveCount(0);
    await axe(page, "calibrate");
    await expect(dlg.getByText("Now read this out loud")).toBeVisible({ timeout: 6000 });
    await expect(dlg.getByText("Keep reading…")).toBeVisible({ timeout: 4000 });
    await expect(dlg.getByText("I'll finish when you stop talking.")).toBeVisible();
    // No Apply button either: it closes by itself and says so.
    await expect(page.getByRole("status").filter({ hasText: "Calibrated" })).toBeVisible({
      timeout: 8000,
    });
    await expect(dlg).toBeHidden();
  });

  test("calibration that never hears you offers to try again", async ({ page }) => {
    await ready(page, "?calibsilent=1");
    await page.getByRole("button", { name: "Recalibrate" }).click();
    const dlg = page.getByRole("dialog", { name: "Calibrate for this room" });
    await expect(dlg.getByText("I didn't hear you")).toBeVisible({ timeout: 8000 });
    await expect(dlg.getByRole("button", { name: "Try again" })).toBeVisible();
    await axe(page, "calibrate unheard");
  });

  test("hear yourself is accessible", async ({ page }) => {
    await ready(page);
    await page.getByRole("button", { name: /Record a test/ }).click();
    await expect(page.getByRole("dialog", { name: "Hear yourself" })).toBeVisible();
    await axe(page, "hear yourself");
    const mon = page.getByRole("dialog").getByRole("switch", { name: "Live monitor" });
    await mon.click();
    await expect(mon).toHaveAttribute("aria-checked", "true");

    // Listen as: a keyboard radio group; the choice is what the monitor and playback use.
    const listen = page.getByRole("radiogroup", { name: "Listen as" });
    const direct = listen.getByRole("radio", { name: /Resona output/ });
    await expect(direct).toHaveAttribute("aria-checked", "true");
    await direct.focus();
    await page.keyboard.press("ArrowRight");
    const call = listen.getByRole("radio", { name: /On a call/ });
    await expect(call).toHaveAttribute("aria-checked", "true");
    await expect(call).toBeFocused();

    // Delay: Live by default; a chip sets it and the latency readout follows.
    const delay = page.getByRole("radiogroup", { name: "Monitor delay" });
    await expect(delay.getByRole("radio", { name: "Live" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await delay.getByRole("radio", { name: "2 s" }).click();
    await expect(page.getByRole("slider", { name: "Delay" })).toHaveValue("2000");
    await expect(
      page.getByRole("status").filter({ hasText: "You hear yourself about 2.1 s" }),
    ).toBeVisible();
    await axe(page, "hear yourself, call + delay");
    await page.screenshot({ path: `${SHOTS}/hear-yourself.png`, fullPage: true });
  });
});

test("a silent mic is explained at the microphone step", async ({ page }) => {
  await ready(page, "?onboarded=0&micsilent=1");
  await page.getByRole("button", { name: "Get started" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("heading", { name: "Pick your microphone" })).toBeVisible();
  const alert = page.getByRole("alert");
  await expect(alert).toContainText("Your mic is sending pure silence");
  await expect(alert.getByRole("button", { name: "Open microphone settings" })).toBeVisible();
  await axe(page, "silent mic");
  await page.screenshot({ path: `${SHOTS}/onboarding-mic-silent.png` });
});

test("onboarding walks through every step accessibly", async ({ page }) => {
  await ready(page, "?onboarded=0&cable=0");
  await axe(page, "onboarding 1");
  await page.screenshot({ path: `${SHOTS}/onboarding-welcome.png` });
  await page.getByRole("button", { name: "Get started" }).click();
  await expect(page.getByRole("heading", { name: "Connect to your call apps" })).toBeFocused();
  await expect(page.getByText("VB-CABLE isn't installed yet")).toBeVisible();
  await axe(page, "onboarding 2");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("heading", { name: "Pick your microphone" })).toBeVisible();
  await axe(page, "onboarding 3");
  await page.getByRole("button", { name: "Continue" }).click();
  // Step 4 goes straight into calibrating, and moves on by itself once it has heard you.
  await expect(page.getByRole("dialog", { name: "Calibrate for this room" })).toBeVisible();
  await axe(page, "onboarding 4");
  await expect(page.getByText("CABLE Output (VB-Audio Virtual Cable)")).toBeVisible({
    timeout: 12000,
  });
  await axe(page, "onboarding 5");
  await page.screenshot({ path: `${SHOTS}/onboarding-call-app.png` });
  await page.getByRole("button", { name: "Finish" }).click();
  await expect(page.getByRole("button", { name: "Settings" })).toBeVisible();
});

test("settings never scroll sideways, even with very long names", async ({ page }) => {
  for (const width of [440, 360]) {
    await page.setViewportSize({ width, height: 760 });
    await page.goto("/?long=1");
    await page.getByRole("button", { name: "Settings" }).click();
    const dlg = page.getByRole("dialog", { name: "Settings" });
    await expect(dlg).toBeVisible();
    // A Wi-Fi rule with the long network name, and the long diagnostics path.
    await dlg.getByRole("button", { name: "Add" }).click();
    await dlg.getByRole("button", { name: "Export diagnostics" }).click();
    await expect(dlg.getByText(/^Saved to/)).toBeVisible();
    const overflow = await dlg.evaluate((d) => {
      const box = d.getBoundingClientRect();
      const body = d.querySelector(".body")!;
      const wide = [...d.querySelectorAll("*")]
        .filter((e) => e.getBoundingClientRect().right > box.right + 1)
        .map((e) => `${e.tagName}.${e.className}`);
      return { scroll: body.scrollWidth - body.clientWidth, wide };
    });
    expect(overflow, `at ${width}px`).toEqual({ scroll: 0, wide: [] });
    await page.screenshot({ path: `screenshots/settings-long-${width}.png`, fullPage: false });
  }
});

test("settings show the last update check and can check now", async ({ page }) => {
  await ready(page);
  await page.getByRole("button", { name: "Settings" }).click();
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const line = dlg.locator(".update [role=status]");
  await expect(line).toHaveText(/You're up to date \(Resona [\d.]+\) · checked 25 min ago\./);
  await dlg.getByRole("button", { name: "Check now" }).click();
  await expect(line).toHaveText("Checking GitHub for updates…");
  await expect(line).toHaveText(/checked just now\./);
});

test("setup installs VB-CABLE in one click", async ({ page }) => {
  await page.goto("/?onboarded=0&cable=0");
  await page.getByRole("button", { name: "Get started" }).click();
  await expect(page.getByText("VB-CABLE isn't installed yet.")).toBeVisible();
  await expect(page.getByText(/donationware by VB-Audio Software/)).toBeVisible();
  await axe(page, "cable install");
  await page.screenshot({ path: `${SHOTS}/onboarding-cable.png` });
  await page.getByRole("button", { name: "Install VB-CABLE" }).click();
  await expect(
    page.getByRole("status").filter({ hasText: "Windows asks for permission" }),
  ).toBeVisible();
  await expect(page.getByText("VB-CABLE found")).toBeVisible();
});

test("a failed VB-CABLE download offers the download page", async ({ page }) => {
  await ready(page, "?cable=0&cablefail=1");
  const banner = page.getByRole("alert").filter({ hasText: "VB-CABLE isn't installed" });
  await banner.getByRole("button", { name: "Install VB-CABLE" }).click();
  await expect(banner.getByText(/Couldn't install automatically/)).toBeVisible();
  await expect(banner.getByRole("button", { name: "Download page" })).toBeVisible();
  await expect(banner.getByRole("button", { name: "Try again" })).toBeEnabled();
});

test("VB-CABLE shows as “Resona Microphone” once renamed", async ({ page }) => {
  // VB-CABLE still has its own names and Windows wants permission to rename it.
  await ready(page, "?cabletidy=0");
  const footer = page.locator("footer");
  await expect(footer).toContainText("your calls (CABLE Output)");
  const offer = page.getByRole("status").filter({ hasText: "Show VB-CABLE as Resona Microphone" });
  await expect(offer).toBeVisible();
  await axe(page, "cable rename offer");
  await page.screenshot({ path: `${SHOTS}/cable-rename-offer.png` });
  await offer.getByRole("button", { name: "Rename it" }).click();
  await expect(offer).toBeHidden();
  await expect(footer).toContainText("your calls (Resona Microphone)");

  // Settings can give VB-CABLE its own names back, and rename it again.
  await page.getByRole("button", { name: "Settings" }).click();
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const toggle = dlg.getByRole("switch", { name: "Call apps show “Resona Microphone”" });
  await expect(toggle).toBeChecked();
  await expect(dlg.getByText(/pick “Resona Microphone” there once/)).toBeVisible();
  await axe(page, "settings cable");
  await toggle.click();
  await expect(dlg.getByText(/VB-CABLE keeps its own names/)).toBeVisible();
  await expect(footer).toContainText("your calls (CABLE Output)");
  await toggle.click();
  await expect(dlg.getByText(/pick “Resona Microphone” there once/)).toBeVisible();
});

test("“Keep VB-CABLE's names” dismisses the rename offer for good", async ({ page }) => {
  await ready(page, "?cabletidy=0");
  const offer = page.getByRole("status").filter({ hasText: "Show VB-CABLE as Resona Microphone" });
  await offer.getByRole("button", { name: "Keep VB-CABLE's names" }).click();
  await expect(offer).toBeHidden();
  await page.getByRole("button", { name: "Settings" }).click();
  await expect(
    page.getByRole("switch", { name: "Call apps show “Resona Microphone”" }),
  ).not.toBeChecked();
});

test("installing VB-CABLE names it “Resona Microphone” for the call apps", async ({ page }) => {
  await page.goto("/?onboarded=0&cable=0");
  await page.getByRole("button", { name: "Get started" }).click();
  await page.getByRole("button", { name: "Install VB-CABLE" }).click();
  await expect(page.getByText("VB-CABLE found")).toBeVisible();
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByText("Resona Microphone (VB-Audio Virtual Cable)")).toBeVisible({
    timeout: 12000,
  });
});

test("voice check: quiet, read, results, apply the fix and check again", async ({ page }) => {
  await ready(page, "?state=open");
  await page.getByRole("button", { name: "Voice check" }).click();
  const dlg = page.getByRole("dialog", { name: "Voice check" });
  await axe(page, "voice check intro");
  await dlg.getByRole("button", { name: "Start" }).click();
  await expect(dlg.getByText(/Stay quiet/)).toBeVisible();
  await expect(dlg.getByRole("list", { name: "Sentences to read" })).toContainText(
    "She sells sea shells",
  );
  // Done is offered once there's enough to judge.
  const done = dlg.getByRole("button", { name: "I'm done" });
  await expect(done).toBeDisabled();
  await expect(dlg.getByText("Now read this out loud")).toBeVisible({ timeout: 5000 });
  await page.screenshot({ path: `${SHOTS}/voice-check-reading.png` });
  await expect(done).toBeEnabled({ timeout: 12_000 });
  await done.click();

  await expect(dlg.getByText("Your microphone").first()).toBeVisible();
  await expect(dlg.getByText("Noise removal is changing your voice")).toBeVisible();
  await expect(dlg.getByText("Background noise removal: Strong → Moderate")).toBeVisible();
  await axe(page, "voice check results");
  await page.screenshot({ path: `${SHOTS}/voice-check-results.png`, fullPage: true });

  // Raw and processed side by side.
  await dlg.getByRole("radio", { name: "Raw mic" }).click();
  await expect(dlg.getByRole("button", { name: "Play raw mic" })).toBeVisible();

  // Save: the folder is shown and can be opened.
  await dlg.getByRole("button", { name: "Save the recordings" }).click();
  await expect(dlg.getByText(/Voice check 1/)).toBeVisible();
  await expect(dlg.getByRole("button", { name: /Open folder/ })).toBeVisible();

  // Apply the suggestion: the slider moves and the next check is clean.
  await dlg.getByRole("button", { name: "Apply and check again" }).click();
  await expect(dlg.getByText("Now read this out loud")).toBeVisible({ timeout: 5000 });
  await expect(done).toBeEnabled({ timeout: 12_000 });
  await done.click();
  await expect(dlg.getByText("Your voice comes through intact")).toBeVisible();
  await expect(dlg.getByText(/up from 85/)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("slider", { name: "Background noise removal" })).toHaveValue(
    /^0\.39/,
  );
});

test("voice check calls out a Bluetooth headset in call mode", async ({ page }) => {
  await ready(page, "?state=open&vcmic=bt");
  await page.getByRole("button", { name: "Voice check" }).click();
  const dlg = page.getByRole("dialog", { name: "Voice check" });
  await dlg.getByRole("button", { name: "Start" }).click();
  await expect(dlg.getByRole("button", { name: "I'm done" })).toBeEnabled({ timeout: 14_000 });
  await dlg.getByRole("button", { name: "I'm done" }).click();
  await expect(dlg.getByText("Your mic sounds like a phone line")).toBeVisible();
});
