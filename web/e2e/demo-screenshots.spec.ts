// The README's screenshots (docs/screenshots/), taken from the static demo
// build so they show only the sample site and its fictional people. Run with
// `scripts/e2e-demo.sh --screenshots`, which builds and serves web/dist-demo.

import { resolve } from "node:path";

import { expect, test, type Browser, type BrowserContextOptions, type Page } from "@playwright/test";

const OUT = resolve(import.meta.dirname, "../../docs/screenshots");
const BASE = "/permo";
const SITE = "demo";

const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 };
const PHONE: BrowserContextOptions = {
  viewport: { width: 375, height: 812 },
  isMobile: true,
  hasTouch: true,
  deviceScaleFactor: 2,
};

async function pageAs(browser: Browser, who: string, options: BrowserContextOptions): Promise<Page> {
  const context = await browser.newContext({
    baseURL: process.env.PERMO_E2E_DEMO_URL ?? "http://127.0.0.1:4173",
    colorScheme: "light",
    ...options,
  });
  const page = await context.newPage();
  page.on("close", () => void context.close());
  await page.goto(`${BASE}/sign-in`);
  await page.getByLabel("Username").fill(who);
  await page.getByLabel("Password", { exact: true }).fill("demo");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page).toHaveURL(new RegExp(`${BASE}/sites/${SITE}/map$`));
  return page;
}

/**
 * Saves a screenshot for the README and returns a sharp copy for the hero.
 * Desktop shots are saved at CSS size (1280 px wide) to keep the files small;
 * `full` keeps the device scale (the phone, shown narrow in the README).
 */
async function shot(page: Page, file: string, full = false): Promise<Buffer> {
  // Let the 3D view and fonts settle.
  await page.waitForTimeout(800);
  await page.screenshot({ path: `${OUT}/${file}`, animations: "disabled", scale: full ? "device" : "css" });
  return page.screenshot({ animations: "disabled" });
}

/** Picks a work type in the map's question bar. */
async function askAbout(page: Page, work: string) {
  await page.locator(".ask__pick").first().click();
  await page.locator(".ask__options").getByRole("button", { name: work, exact: true }).click();
}

async function to3d(page: Page) {
  await page.getByRole("radiogroup", { name: "View" }).getByRole("radio", { name: "3D", exact: true }).click();
  await expect(page.locator(".scene__canvas canvas")).toBeVisible({ timeout: 20_000 });
}

/** The desktop map and the phone's Check here, side by side on one image. */
async function hero(browser: Browser, desktopPng: Buffer, phonePng: Buffer) {
  const data = (png: Buffer) => `data:image/png;base64,${png.toString("base64")}`;
  // 1720 px wide: twice the README's column, from sharp (device-scale) sources.
  const context = await browser.newContext({ viewport: { width: 1720, height: 900 }, deviceScaleFactor: 1 });
  const page = await context.newPage();
  await page.setContent(`<!doctype html><html><body style="margin:0;background:transparent">
    <div id="hero" style="position:relative;width:1720px;height:900px">
      <img src="${data(desktopPng)}" style="position:absolute;left:0;top:40px;width:1280px;border-radius:14px;
        box-shadow:0 10px 40px rgba(15,23,42,.25);border:1px solid #d4d4d8" />
      <img src="${data(phonePng)}" style="position:absolute;right:0;top:0;width:375px;border-radius:32px;
        box-shadow:0 16px 48px rgba(15,23,42,.35);border:8px solid #18181b" />
    </div></body></html>`);
  await page.waitForFunction(() => [...document.images].every((i) => i.complete && i.naturalWidth > 0));
  await page.locator("#hero").screenshot({ path: `${OUT}/hero.png`, omitBackground: true });
  await context.close();
}

test("demo_screenshots", async ({ browser }) => {
  test.setTimeout(300_000);

  // The map as the area authority: gas line work right now (allowed on level 1
  // and in the level 2 plant room, not elsewhere), the level 2 office picked.
  const bob = await pageAs(browser, "bob", DESKTOP);
  await askAbout(bob, "Gas line work");
  await bob.locator('button[data-space="L2-office"]').click();
  await expect(bob.locator("section.answer .answer__verdict--red")).toBeVisible();
  const mapPng = await shot(bob, "map.png");

  // The 3D cutaway: the level 1 plant room's unsafe air on the hot work question.
  await askAbout(bob, "Hot work");
  await bob.locator('button[data-space="L1-plant-room"]').click();
  await expect(bob.locator("section.answer .answer__verdict--red")).toBeVisible();
  await to3d(bob);
  await shot(bob, "map-3d.png");

  // A permit with its signatures, isolation and history.
  await bob.goto(`${BASE}/sites/${SITE}/permits/GAS-1`);
  await expect(bob.getByRole("heading", { name: "Gas line work in the level 2 plant room" })).toBeVisible();
  await shot(bob, "permit.png");
  await bob.close();

  // Isolations as the isolation authority.
  const iris = await pageAs(browser, "iris", DESKTOP);
  await iris.goto(`${BASE}/sites/${SITE}/isolations`);
  await expect(iris.locator("main")).toContainText("ISO-1");
  await shot(iris, "isolations.png");
  await iris.close();

  // Gas tests as the gas tester: the level 1 plant room's failed test.
  const gary = await pageAs(browser, "gary", DESKTOP);
  await gary.goto(`${BASE}/sites/${SITE}/gas`);
  await expect(gary.getByRole("region", { name: "Spaces", exact: true })).toContainText("Unsafe air: Flammable gas");
  await shot(gary, "gas.png");
  await gary.close();

  // Training as the competency assessor: fiona's fire watch expired.
  const cara = await pageAs(browser, "cara", DESKTOP);
  await cara.goto(`${BASE}/sites/${SITE}/people`);
  await expect(cara.getByRole("region", { name: "Fiona (fire watch)", exact: true })).toContainText("Expired on");
  await shot(cara, "people.png");
  await cara.close();

  // Help, opened on the article about lapsed training.
  const fiona = await pageAs(browser, "fiona", DESKTOP);
  await fiona.goto(`${BASE}/sites/${SITE}/help/training-not-current`);
  await expect(fiona.getByRole("heading", { level: 1 })).toContainText("training is not current");
  await shot(fiona, "help.png");
  await fiona.close();

  // Check here on a phone: hot work in the level 1 plant room. No: GAS-1 is
  // under way nearby (the first reason); the unsafe air is among the rest.
  const phone = await pageAs(browser, "fiona", PHONE);
  await phone.goto(`${BASE}/sites/${SITE}/check`);
  await phone.getByRole("button", { name: "Level 1 plant room" }).click();
  await phone.getByRole("button", { name: "Hot work" }).click();
  await expect(phone.locator(".phone-verdict__word")).toHaveText("No.");
  const phonePng = await shot(phone, "check-here-phone.png", true);
  await phone.close();

  await hero(browser, mapPng, phonePng);
});
