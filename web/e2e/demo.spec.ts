// The static demo build (pnpm build:demo, base /permo/) on its committed
// recordings (web/public/demo/recordings.json, written by
// scripts/record-demo.mjs): no server, nothing saved. Run with
// scripts/e2e-demo.sh, which serves web/dist-demo and sets PERMO_E2E_DEMO_URL.
//
// The recorded site is the demo seed's: GAS-1 active in the level 2 plant
// room, the level 1 plant room's air unsafe after a failed gas test, and
// fiona's fire-watch course expired last month.

import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Browser, type Page } from "@playwright/test";

const SITE = "demo";
const BASE = "/permo";
const PHONE = { viewport: { width: 375, height: 812 }, isMobile: true, hasTouch: true } as const;
const READ_ONLY = "This is a demo — nothing is saved";

async function signIn(page: Page, who: string): Promise<void> {
  await page.goto(`${BASE}/sign-in`);
  // The sample people are listed; every password is demo.
  await expect(page.getByRole("list", { name: "Sample people" })).toContainText(who);
  await page.getByLabel("Username").fill(who);
  await page.getByLabel("Password", { exact: true }).fill("demo");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page).toHaveURL(new RegExp(`${BASE}/sites/${SITE}/map$`));
}

/** A page in a fresh context (own session) signed in as `who`; closing the page closes it. */
async function pageAs(browser: Browser, who: string, options: Parameters<Browser["newContext"]>[0] = {}) {
  const context = await browser.newContext({
    baseURL: process.env.PERMO_E2E_DEMO_URL ?? "http://127.0.0.1:4173",
    ...options,
  });
  const page = await context.newPage();
  page.on("close", () => void context.close());
  await signIn(page, who);
  return page;
}

async function axeClean(page: Page, name: string) {
  const results = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]).analyze();
  expect(
    results.violations
      .filter((v) => v.impact === "serious" || v.impact === "critical")
      .map((v) => `${name}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`),
  ).toEqual([]);
}

/** Opens Check here for the level 1 plant room and asks about hot work. */
async function checkLevel1PlantRoom(page: Page) {
  await page.goto(`${BASE}/sites/${SITE}/check`);
  await page.getByRole("button", { name: "Level 1 plant room" }).click();
  await page.getByRole("button", { name: "Hot work" }).click();
  return page.locator("section.phone-answer");
}

test("fiona_reads_the_demo_and_nothing_is_saved", async ({ browser }) => {
  const page = await pageAs(browser, "fiona");
  await expect(page.getByText("Demo with sample data — nothing you do is saved")).toBeVisible();
  await expect(page.getByText("Permo is not certified safety software")).toBeVisible();

  // GAS-1 from the permit list.
  await page.goto(`${BASE}/sites/${SITE}/permits`);
  await page.getByRole("link", { name: /GAS-1/ }).first().click();
  await expect(page).toHaveURL(new RegExp(`${BASE}/sites/${SITE}/permits/GAS-1$`));
  await expect(page.getByRole("heading", { name: "Gas line work in the level 2 plant room" })).toBeVisible();
  await expect(page.locator("main")).toContainText("Gas line work in the level 2 plant room");
  await expect(page.locator("main")).toContainText("Isolated under ISO-1");

  // Her fire watch expired (recorded last month, still in the past today),
  // and Help explains what that means.
  await page.goto(`${BASE}/sites/${SITE}/me`);
  const main = page.locator("main");
  await expect(main).toContainText("Fire watch");
  const expired = (await main.innerText()).match(/Expired on (\d{1,2} [A-Z][a-z]+ \d{4})/);
  expect(expired, "fiona's fire watch shows as expired").not.toBeNull();
  expect(Date.parse(`${expired?.[1] ?? ""} UTC`)).toBeLessThan(Date.now());
  await expect(main).toContainText("Missing for fire watch");
  await page.goto(`${BASE}/sites/${SITE}/help/training-not-current`);
  await expect(page.getByRole("heading", { level: 1 })).toContainText("training is not current");
  await expect(page.locator("main")).toContainText("you can still suspend work");

  // Check here: the level 1 plant room's air is unsafe; the answer is the
  // recorded one and says nothing is saved.
  const answer = await checkLevel1PlantRoom(page);
  await expect(answer.locator(".phone-verdict__word")).toHaveText("No.");
  await expect(answer).toContainText("Hot work is not allowed here right now.");
  const air = page.getByRole("region", { name: "Air here" });
  await expect(air).toContainText("Unsafe air: Flammable gas");
  await expect(page.getByText("Answer from the sample data — not saved.")).toBeVisible();
  await expect(page.getByText("This check is recorded in the site log.")).toHaveCount(0);

  // A signed action (reporting gas) opens with the real statement but ends
  // in the demo notice.
  await air.getByRole("button", { name: "Report gas" }).click();
  const report = air.getByRole("form", { name: "Report gas" });
  await report.getByLabel("Flammable gas").check();
  await report.getByLabel("What did you notice?").fill("Smell of gas by the boiler");
  await report.getByRole("button", { name: "Continue to sign" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("region", { name: "Statement text" })).toContainText(
    "I report that I smelled, saw or measured gas in this space",
  );
  await dialog.getByLabel("I have read this statement").check();
  await dialog.getByRole("button", { name: "Continue" }).click();
  await dialog.getByLabel("Your password").fill("demo");
  await dialog.getByRole("button", { name: "Sign", exact: true }).click();
  await expect(dialog).toContainText(READ_ONLY);
  await page.close();
});

test("deep_link_reload", async ({ browser }) => {
  const page = await pageAs(browser, "fiona");
  await page.goto(`${BASE}/sites/${SITE}/permits/GAS-1`);
  await expect(page.getByRole("heading", { name: "Gas line work in the level 2 plant room" })).toBeVisible();
  await page.reload();
  await expect(page).toHaveURL(new RegExp(`${BASE}/sites/${SITE}/permits/GAS-1$`));
  await expect(page.getByRole("heading", { name: "Gas line work in the level 2 plant room" })).toBeVisible();
  await expect(page.locator("main")).toContainText("Gas line work in the level 2 plant room");
  await page.close();
});

test("demo_axe_clean_desktop_and_phone", async ({ browser }) => {
  const desktop = await pageAs(browser, "fiona");
  await axeClean(desktop, "map, desktop");
  await desktop.goto(`${BASE}/sites/${SITE}/permits/GAS-1`);
  await expect(desktop.locator("main")).toContainText("Gas line work in the level 2 plant room");
  await axeClean(desktop, "permit, desktop");
  await checkLevel1PlantRoom(desktop);
  await expect(desktop.locator(".phone-verdict__word")).toHaveText("No.");
  await axeClean(desktop, "check here, desktop");
  await desktop.close();

  // On a phone the screens are the permit and Check here.
  const phone = await pageAs(browser, "fiona", PHONE);
  await phone.goto(`${BASE}/sites/${SITE}/permits/GAS-1`);
  await expect(phone.locator("main")).toContainText("Gas line work in the level 2 plant room");
  await axeClean(phone, "permit, 375 px");
  await checkLevel1PlantRoom(phone);
  await expect(phone.locator(".phone-verdict__word")).toHaveText("No.");
  await axeClean(phone, "check here, 375 px");
  expect(await phone.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  await phone.close();
});
