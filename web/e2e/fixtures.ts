// Shared helpers for the end-to-end tests: the seeded demo's people, a
// browser context signed in as one of them, and an HTTP client (the seed's
// own) to set up state the test is not about.

import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { test as base, expect, type Browser, type BrowserContext, type Page } from "@playwright/test";

import {
  DEMO_PASSWORD,
  PACK_ID,
  PEOPLE,
  SITE_FILE,
  VOCABULARY,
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

/**
 * Level 3, right above the level 2 plant room: hot work here is blocked by
 * the seed's gas-line work GAS-1 (its sparks reach one floor down, GAS-1's
 * flammable atmosphere reaches 3 m up) but stays out of the reach of the
 * level 1 plant room's failed gas test (flammable gas reaching up to 7 m),
 * so an emergency override can cover it (an override never covers unsafe air).
 */
export const ABOVE_PLANT_ROOM = { type: "box", min: { x: 0, y: 0, z: 8 }, max: { x: 10, y: 10, z: 12 } } as const;

export function baseUrl(): string {
  return process.env.PERMO_E2E_BASE_URL ?? "http://127.0.0.1:8080";
}

/**
 * The second server instance on the same database (scripts/e2e.sh), or
 * undefined when the run has only one.
 */
export function baseUrlB(): string | undefined {
  return process.env.PERMO_E2E_BASE_URL_B;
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

/**
 * Gives `who` a second site (a copy of the demo's model and packs, `site` as
 * its id), so that signing in shows the site picker instead of going
 * straight to the only site. Nothing else uses the new site.
 */
export async function addSecondSite(who: Person, site: string): Promise<void> {
  const root = await apiAs("root");
  const person = await apiAs(who);
  try {
    const head = await root.get(`/api/sites/${SITE}`);
    const repo = resolve(import.meta.dirname, "../..");
    await root.post("/api/sites", {
      site,
      site_model_toml: readFileSync(resolve(repo, SITE_FILE), "utf8").replace(
        /^id = "demo"$/m,
        `id = "${site}"`,
      ),
      vocabulary_toml: readFileSync(resolve(repo, VOCABULARY), "utf8"),
      packs: head.packs,
      admins: [root.actor, person.actor],
    });
  } finally {
    await root.signOut();
    await person.signOut();
  }
}

export const test = base;
