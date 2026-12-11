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
      page.getByRole("button", { name: /^Mute/ }),
      page.getByRole("meter", { name: "Your mic level" }),
      page.getByRole("meter", { name: "What others hear level" }),
    ])
      await expect(el).toBeInViewport({ ratio: 1 });
  });

  test("mute button and Ctrl+Alt+M toggle manual mute", async ({ page }) => {
    await ready(page);
    const btn = page.getByRole("button", { name: /^Mute/ });
    await btn.click();
    await expect(page.getByRole("button", { name: /^Unmute/ })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.locator(".state .label")).toHaveText("Muted");
    await page.locator("body").press("Control+Alt+KeyM");
    await expect(page.getByRole("button", { name: /^Mute/ })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
  });

  test("places are a keyboard radio group with explained choices", async ({ page }) => {
    await ready(page, "?state=open");
    const places = page.getByRole("radiogroup", { name: "Where are you?" });
    const quiet = places.getByRole("radio", { name: "Quiet room" });
    await expect(quiet).toHaveAttribute("aria-checked", "true");
    await expect(quiet).toHaveAccessibleDescription("Home or a quiet office");
    await quiet.focus();
    await page.keyboard.press("ArrowRight");
    const busy = places.getByRole("radio", { name: "Busy place" });
    await expect(busy).toHaveAttribute("aria-checked", "true");
    await expect(busy).toBeFocused();
    await expect(page.getByRole("slider", { name: "Background noise removal" })).toBeVisible();
    await expect(page.getByRole("slider", { name: "Voice warmth" })).toBeVisible();
    // The main screen has only the two everyday sliders.
    await expect(page.getByRole("slider")).toHaveCount(2);
  });

  test("hear yourself works from the main screen", async ({ page }) => {
    await ready(page, "?state=open");
    const listen = page.getByRole("switch", { name: "Listen to my voice" });
    await listen.click();
    await expect(listen).toHaveAttribute("aria-checked", "true");
    const when = page.getByRole("radiogroup", { name: "When to hear it" });
    await expect(when.getByRole("radio", { name: "As I talk" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await when.getByRole("radio", { name: "3 s later" }).click();
    await expect(when.getByRole("radio", { name: "3 s later" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await axe(page, "main screen, listening");
    await page.screenshot({ path: `${SHOTS}/simple-listening.png`, fullPage: true });
  });

  test("turning Resona off compares with the raw mic", async ({ page }) => {
    await ready(page);
    const ab = page.getByRole("switch", { name: "Turn Resona off to compare" });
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
  test.use({ viewport: { width: 920, height: 760 } });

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

  test("calibration runs silence then speech", async ({ page }) => {
    await ready(page);
    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("button", { name: /Calibrate/ }).click();
    const dlg = page.getByRole("dialog", { name: "Calibrate for this room" });
    await axe(page, "calibrate");
    await dlg.getByRole("button", { name: "Start" }).click();
    await expect(dlg.getByText("Stay quiet…")).toBeVisible();
    await expect(dlg.getByText("Now talk normally")).toBeVisible({ timeout: 6000 });
    await expect(dlg.getByRole("button", { name: "Apply" })).toBeVisible({ timeout: 6000 });
    await dlg.getByRole("button", { name: "Apply" }).click();
    await expect(page.getByRole("status").filter({ hasText: "Calibrated" })).toBeVisible();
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
  await axe(page, "onboarding 4");
  await page.getByRole("button", { name: "Skip" }).click();
  await expect(page.getByText("CABLE Output (VB-Audio Virtual Cable)")).toBeVisible();
  await axe(page, "onboarding 5");
  await page.screenshot({ path: `${SHOTS}/onboarding-call-app.png` });
  await page.getByRole("button", { name: "Finish" }).click();
  await expect(page.getByRole("button", { name: "Settings" })).toBeVisible();
});
