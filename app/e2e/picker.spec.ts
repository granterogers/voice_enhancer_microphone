import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

// The tray pop-up (picker.html) against its simulated devices: Shure MV7 is the default mic,
// the laptop speakers the default output; VB-CABLE's output is listed first as "Resona".

test.use({ viewport: { width: 340, height: 760 } });

async function open(page: Page, query = "") {
  await page.goto(`/picker.html?still=1&state=open${query}`);
  await expect(page.getByRole("listbox", { name: "Microphone" })).toBeVisible();
}

const mics = (page: Page) => page.getByRole("listbox", { name: "Microphone" });
const outs = (page: Page) => page.getByRole("listbox", { name: "Speakers & headphones" });

test("lists Resona first, marks the defaults and passes axe", async ({ page }) => {
  await open(page);
  const names = await mics(page)
    .getByRole("option")
    .evaluateAll((els) => els.map((e) => e.querySelector(".name")?.textContent));
  expect(names[0]).toBe("Resona (cleaned voice)");
  await expect(mics(page).getByRole("option", { selected: true })).toHaveAccessibleName(
    "Shure MV7",
  );
  await expect(outs(page).getByRole("option", { selected: true })).toHaveAccessibleName(
    "Realtek(R) Audio",
  );
  // VB-CABLE's input is never offered as speakers.
  await expect(outs(page).getByRole("option")).toHaveCount(2);
  const r = await new AxeBuilder({
    page: page as unknown as ConstructorParameters<typeof AxeBuilder>[0]["page"],
  })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual(
    [],
  );
  await page.locator("main.picker").screenshot({ path: "screenshots/tray-picker.png" });
});

test("picking a mic and speakers moves the check and the volume", async ({ page }) => {
  await open(page);
  await mics(page).getByRole("option", { name: "Realtek(R) Audio" }).click();
  await expect(mics(page).getByRole("option", { selected: true })).toHaveAccessibleName(
    "Realtek(R) Audio",
  );
  await expect(page.getByRole("button", { name: "Mute Realtek(R) Audio" }).first()).toBeVisible();

  await outs(page).getByRole("option", { name: "Jabra Evolve2 65" }).click();
  await expect(outs(page).getByRole("option", { selected: true })).toHaveAccessibleName(
    "Jabra Evolve2 65",
  );
  await expect(page.getByRole("button", { name: "Mute Jabra Evolve2 65" })).toBeVisible();
});

test("choosing Resona keeps the real mic's volume and says where Resona listens", async ({
  page,
}) => {
  await open(page);
  await mics(page)
    .getByRole("option", { name: /^Resona/ })
    .click();
  await expect(mics(page).getByRole("option", { selected: true })).toHaveAccessibleName(
    /^Resona \(cleaned voice\)/,
  );
  await expect(
    mics(page).getByRole("option", { name: /Shure MV7\. Resona is listening/ }),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "Mute Shure MV7" })).toBeVisible();
});

test("keyboard: arrows move focus without switching, Enter picks", async ({ page }) => {
  await open(page);
  await mics(page).getByRole("option", { selected: true }).focus();
  await page.keyboard.press("ArrowUp");
  await expect(mics(page).getByRole("option", { name: "Realtek(R) Audio" })).toBeFocused();
  await expect(mics(page).getByRole("option", { selected: true })).toHaveAccessibleName(
    "Shure MV7",
  );
  await page.keyboard.press("Enter");
  await expect(mics(page).getByRole("option", { selected: true })).toHaveAccessibleName(
    "Realtek(R) Audio",
  );
});

test("volume slider and mute", async ({ page }) => {
  await open(page);
  const slider = page.getByRole("slider", { name: "Speaker volume" });
  await slider.fill("0.3");
  await expect(page.locator("output[for=pk-out-vol]")).toHaveText("30%");
  await page.getByRole("button", { name: "Mute Realtek(R) Audio" }).click();
  await expect(page.locator("output[for=pk-out-vol]")).toHaveText("Muted");
  await expect(page.getByRole("button", { name: "Unmute Realtek(R) Audio" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
});

test("shows Resona's live state and both level meters", async ({ page }) => {
  await open(page);
  await expect(page.locator(".gate")).toHaveText("Live");
  for (const name of ["Your mic level", "What others hear level"]) {
    const m = page.getByRole("meter", { name });
    await expect(m).toBeVisible();
    await expect
      .poll(async () => Number(await m.getAttribute("aria-valuenow")))
      .toBeGreaterThan(-60);
  }
});

test("a muted Resona says so in the card", async ({ page }) => {
  await page.goto("/picker.html?still=1&state=manual_mute");
  await expect(page.locator(".gate")).toHaveText("Muted");
});
