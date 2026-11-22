// Shared helpers for the end-to-end tests: the seeded demo's people, a
// browser context signed in as one of them, and an HTTP client (the seed's
// own) to set up state the test is not about.

import { test as base, expect, type Browser, type BrowserContext, type Page } from "@playwright/test";

import {
  DEMO_PASSWORD,
  PACK_ID,
  PEOPLE,
  PermoApi,
  SITE,
  spaceShape,
} from "../../scripts/demo-seed.mjs";

export { expect };
export { DEMO_PASSWORD, PACK_ID, SITE, spaceShape };

export type Person = keyof typeof PEOPLE;

export const HOT_WORK = `${PACK_ID}/hot-work`;
const HOUR = 3_600_000;

/** A box on level 2, 45 m from the plant room: green for hot work in the demo. */
export const FAR_BOX = { type: "box", min: { x: 55, y: 0, z: 4 }, max: { x: 58, y: 5, z: 8 } } as const;

export function baseUrl(): string {
  return process.env.PERMO_E2E_BASE_URL ?? "http://127.0.0.1:8080";
}

/** Signs `who` in through the sign-in screen; lands on the demo site's map. */
export async function signIn(page: Page, who: Person): Promise<void> {
  await page.goto("/sign-in");
  await page.getByLabel("Username").fill(who);
  await page.getByLabel("Password", { exact: true }).fill(DEMO_PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page).toHaveURL(new RegExp(`/sites/${SITE}/map`));
}

/** A fresh browser context (own session) signed in as `who`. */
export async function contextAs(
  browser: Browser,
  who: Person,
  options: Parameters<Browser["newContext"]>[0] = {},
): Promise<{ context: BrowserContext; page: Page }> {
  const context = await browser.newContext({ baseURL: baseUrl(), ...options });
  const page = await context.newPage();
  await signIn(page, who);
  return { context, page };
}

/** Waits until the header says the live feed is connected and current. */
export async function waitLive(page: Page): Promise<void> {
  await expect(page.locator(".live--on")).toBeVisible({ timeout: 20_000 });
}

/** An HTTP client signed in as `who` (the seed's client). */
export async function apiAs(who: Person): Promise<PermoApi> {
  const api = new PermoApi(baseUrl());
  await api.signIn(who);
  return api;
}

/** Creates a hot-work permit held by alice and returns its id. */
export async function hotWorkPermit(
  alice: PermoApi,
  permit: string,
  volume: unknown,
): Promise<string> {
  const now = Date.now();
  await alice.createPermit(SITE, {
    permit,
    permitType: HOT_WORK,
    holder: alice.actor,
    volume,
    start: now,
    end: now + 4 * HOUR,
  });
  return permit;
}

/**
 * Signs the open signing dialog: checks the statement is shown in full
 * before any password field, acknowledges it, enters the password, signs
 * and returns the dialog for the outcome.
 */
export async function signInDialog(page: Page, statementStart: string) {
  const dialog = page.getByRole("dialog");
  const statement = dialog.getByRole("region", { name: "Statement text" });
  await expect(statement).toContainText(statementStart);
  // The password is asked only after the statement has been read.
  await expect(dialog.getByLabel("Your password")).toHaveCount(0);
  await dialog.getByLabel("I have read this statement").check();
  await dialog.getByRole("button", { name: "Continue" }).click();
  await dialog.getByLabel("Your password").fill(DEMO_PASSWORD);
  await dialog.getByRole("button", { name: "Sign", exact: true }).click();
  return dialog;
}

export const test = base;
