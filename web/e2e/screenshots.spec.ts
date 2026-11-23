// Screenshots of each main screen, desktop and phone, for the owner's review
// (docs/web-ui/screenshots/). Run with `scripts/e2e.sh --screenshots`.

import { resolve } from "node:path";

import type { Browser, Page } from "@playwright/test";

import { FAR_BOX, SITE, apiAs, contextAs, expect, hotWorkPermit, spaceShape, test, waitLive } from "./fixtures";

const OUT = resolve(import.meta.dirname, "../../docs/web-ui/screenshots");

const SIZES = {
  desktop: { viewport: { width: 1280, height: 860 } },
  phone: { viewport: { width: 375, height: 812 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 },
} as const;

type Size = keyof typeof SIZES;

async function shot(page: Page, name: string, size: Size) {
  // Let the 3D view and fonts settle.
  await page.waitForTimeout(800);
  await page.screenshot({ path: `${OUT}/${name}-${size}.png`, fullPage: true, animations: "disabled" });
}

async function screens(browser: Browser, size: Size) {
  const opts = SIZES[size];

  const anon = await browser.newContext(opts);
  const signInPage = await anon.newPage();
  await signInPage.goto("/sign-in");
  await expect(signInPage.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await shot(signInPage, "sign-in", size);
  await anon.close();

  const { context, page } = await contextAs(browser, "bob", opts);
  await waitLive(page);
  // The home of a site.
  await page.goto(`/sites/${SITE}`);
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  await shot(page, "overview", size);
  await page.goto(`/sites/${SITE}/map`);
  await page.locator(".ask__pick").first().click();
  await page.locator(".ask__options").getByRole("button", { name: "Hot work", exact: true }).click();
  // A phone shows one level at a time.
  if (size === "phone") await page.getByRole("tab", { name: "Level 2", exact: true }).click();
  await page.locator('button[data-space="L2-plant-room"]').click();
  await expect(page.locator("section.answer .answer__verdict--red")).toBeVisible();
  await shot(page, "map", size);

  if (size === "desktop") {
    // The same question in the 3D cutaway.
    await page.getByRole("radiogroup", { name: "View" }).getByRole("radio", { name: "3D", exact: true }).click();
    await expect(page.locator(".scene__canvas canvas")).toBeVisible({ timeout: 20_000 });
    await shot(page, "map-3d", size);
    await page.getByRole("radiogroup", { name: "View" }).getByRole("radio", { name: "Plans", exact: true }).click();
  }

  await page.goto(`/sites/${SITE}/permits`);
  await expect(page.getByRole("table", { name: "Permits" })).toBeVisible();
  await shot(page, "permits", size);

  if (size === "desktop") {
    // The three-column workspace: the queue, the permit, its context.
    await page.getByRole("link", { name: "SHOT-1" }).click();
    await expect(page.getByRole("heading", { name: "History" })).toBeVisible();
    await shot(page, "permits-workspace", size);
  }

  await page.goto(`/sites/${SITE}/permits/SHOT-1`);
  await expect(page.getByRole("heading", { name: "History" })).toBeVisible();
  await shot(page, "permit", size);

  await page.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(page.getByRole("region", { name: "Statement text" })).toBeVisible();
  await page.getByLabel("I have read this statement").check();
  await shot(page, "sign-dialog", size);
  await page.getByRole("button", { name: "Cancel" }).click();

  await page.goto(`/sites/${SITE}/check`);
  await page.getByRole("button", { name: "Level 2 plant room" }).click();
  await page.getByRole("button", { name: "Hot work" }).click();
  await expect(page.locator("section.phone-answer")).toBeVisible();
  await shot(page, "check-here", size);

  if (size === "phone") {
    await page.goto(`/sites/${SITE}/me`);
    await expect(page.getByRole("heading", { name: "Me" })).toBeVisible();
    await shot(page, "me", size);
  }

  await context.close();
}

async function overrideScreens(browser: Browser, size: Size) {
  const opts = SIZES[size];
  const bob = await contextAs(browser, "bob", opts);
  await bob.page.goto(`/sites/${SITE}/overrides`);
  await expect(bob.page.getByRole("table")).toBeVisible();
  await shot(bob.page, "overrides", size);
  await bob.context.close();

  const olga = await contextAs(browser, "olga", opts);
  await olga.page.goto(`/sites/${SITE}/permits/SHOT-OV`);
  await expect(olga.page.locator(".permit__override")).toBeVisible();
  await shot(olga.page, "override", size);
  await olga.context.close();
}

test("screenshots", async ({ browser }) => {
  test.setTimeout(240_000);
  const alice = await apiAs("alice");
  await hotWorkPermit(alice, "SHOT-1", FAR_BOX);
  await alice.transitionOk(SITE, "SHOT-1", "request");
  await hotWorkPermit(alice, "SHOT-OV", await spaceShape(alice, "L2-plant-room"));
  await alice.transitionOk(SITE, "SHOT-OV", "request");
  await alice.signOut();

  await screens(browser, "desktop");
  await screens(browser, "phone");

  // A blocked permit under an emergency override, for the report and its page.
  const olga = await apiAs("olga");
  const sig = await olga.signature(SITE, "override");
  await olga.post(`/api/sites/${SITE}/permits/SHOT-OV/override`, {
    reason: "Gas valve seized; torch needed to free it",
    category: "life-safety",
    duration_minutes: 45,
    ...sig,
  });
  await olga.signOut();

  await overrideScreens(browser, "desktop");
  await overrideScreens(browser, "phone");
});
