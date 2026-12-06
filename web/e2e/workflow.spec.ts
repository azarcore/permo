// The web UI against a real server and database (scripts/e2e.sh). The demo
// seed has GAS-1 (gas-line work) active in the level 2 plant room, joined to
// isolation ISO-1 (the level 2 gas supply, locked out: the plant room is
// marked locked out), and the system LV-2 defined but not locked out; gary's
// passing gas tests of the plant room and the level 3 roof access, CSE-1
// (confined-space entry) active at the roof access on that evidence, and a
// failed test of the level 1 plant room (flammable gas 14 % LEL: its air is
// unsafe). The pack requires training: the seed has cara (competency
// assessor) record every signer's courses and alice's holder courses
// (current), and fiona's fire watch expired last month, so her fire-watch
// role can't be used (she still reports gas and lost isolations, which need
// no training). Tests run in this order and share the site; each makes its
// own permits.

import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";

import { EVENT_KINDS, isEventOf, type EventKind } from "../src/api/events";
import {
  ABOVE_PLANT_ROOM,
  DEMO_PASSWORD,
  FAR_BOX,
  PACK_ID,
  SITE,
  addSecondSite,
  apiAs,
  baseUrl,
  baseUrlB,
  contextAs,
  expect,
  hotWorkPermit,
  signIn,
  signInDialog,
  spaceShape,
  test,
  waitLive,
} from "./fixtures";

// A row of the accessible space list (a button), and a room on a plan sheet
// (an SVG group with role "button", named "<room>, <verdict>").
const space = (page: Page, id: string) => page.locator(`button[data-space="${id}"]`);
const room = (page: Page, id: string) => page.locator(`g[role="button"][data-space="${id}"]`);

/** Answers the map's question for another kind of work ("Can I do <work> ...?"). */
async function chooseWork(page: Page, name: string) {
  await page.locator(".ask__pick").first().click();
  await page.locator(".ask__options").getByRole("button", { name, exact: true }).click();
  await expect(page.locator(".ask__pick").first()).toHaveText(name);
}

/** The permit's progress: the step bar's current step ("Active: suspended ..."). */
const currentStep = (page: Page) =>
  page.getByRole("list", { name: "Progress" }).locator('li[aria-current="step"]');

/** At 375 px: no horizontal scrolling, and every visible control is at least 44 × 44 px. */
async function assertPhoneLayout(page: Page) {
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow, "no horizontal scrolling at 375 px").toBeLessThanOrEqual(0);
  // Every visible control is at least 44 × 44 px (a checkbox or radio
  // counts by its label).
  const small = await page.evaluate(() => {
    const out: string[] = [];
    const controls = document.querySelectorAll<HTMLElement>(
      "button, a[href], select, input, textarea, summary",
    );
    for (const el of controls) {
      const target =
        el instanceof HTMLInputElement && (el.type === "checkbox" || el.type === "radio")
          ? (el.closest("label") ?? el)
          : el;
      const r = target.getBoundingClientRect();
      const style = getComputedStyle(target);
      if (r.width === 0 || r.height === 0 || style.visibility === "hidden") continue;
      // The skip link is off screen until focused.
      if (r.bottom < 0 || r.right < 0) continue;
      if (r.width < 44 || r.height < 44) {
        out.push(
          `${target.tagName.toLowerCase()} "${(target.textContent ?? "").trim().slice(0, 30)}" ${Math.round(r.width)}×${Math.round(r.height)}`,
        );
      }
    }
    return out;
  });
  expect(small, "controls smaller than 44 × 44 px").toEqual([]);
}

/**
 * On a phone, the check's verdict (the word "No." / "Yes." and its sentence)
 * is on screen without scrolling: measured from the top of the page
 * (whatever the page scrolled to by itself), the verdict box ends above the
 * bottom tab bar of the first screenful, even where a "Locked out here" card
 * is shown for the space.
 */
async function assertVerdictOnScreen(page: Page) {
  const verdict = page.locator(".phone-verdict");
  await expect(verdict.locator(".phone-verdict__word")).toBeVisible();
  const fit = await verdict.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const bar = document.querySelector('nav[aria-label="Main sections"]')?.getBoundingClientRect();
    return {
      bottom: Math.round(r.bottom + window.scrollY),
      limit: Math.round(window.innerHeight - (bar?.height ?? 0)),
    };
  });
  expect(fit.bottom, `the verdict ends above the tab bar of the first screen (${fit.limit} px)`).toBeLessThanOrEqual(fit.limit);
}

/**
 * On a phone, the "Air here" card of Check here follows the answer: the
 * verdict is on the first screen (above the tab bar) and the card starts
 * below the verdict box.
 */
async function assertAirBelowVerdict(page: Page) {
  await assertVerdictOnScreen(page);
  const air = page.getByRole("region", { name: "Air here" });
  await expect(air).toBeVisible();
  const verdictBottom = await page.locator(".phone-verdict").evaluate((el) => el.getBoundingClientRect().bottom);
  const airTop = await air.evaluate((el) => el.getBoundingClientRect().top);
  expect(airTop, "the Air here card is below the verdict").toBeGreaterThanOrEqual(verdictBottom);
}

async function showView(page: Page, name: "Plans" | "3D") {
  await page
    .getByRole("radiogroup", { name: "View" })
    .getByRole("radio", { name, exact: true })
    .click();
}

test("sr_web_002_map_shows_red_with_reasons", async ({ page }) => {
  await signIn(page, "alice");
  await waitLive(page);
  await chooseWork(page, "Hot work");

  const plantRoom = room(page, "L2-plant-room");
  await expect(plantRoom).toHaveClass(/room--red/);
  // The seed's gas supply isolation locks the plant room out: said, not coloured.
  await expect(plantRoom).toHaveAttribute("aria-label", "Level 2 plant room, Not allowed, locked out");
  // A space out of the gas-line work's reach is not red: hot work beside the
  // seed's confined-space entry CSE-1 is conditional on a gas test.
  await expect(room(page, "L3-roof-access")).toHaveClass(/room--conditional/);

  await plantRoom.click();
  const panel = page.locator("section.answer");
  await expect(panel.getByRole("heading", { name: "Level 2 plant room" })).toBeVisible();
  await expect(panel.locator(".answer__verdict--red")).toContainText("No, not right now");
  // The reasons are plain words; the server's own message and source are under Details.
  await panel.getByText("Details", { exact: true }).first().click();
  await expect(panel.locator(".answer__reasons")).toContainText("gas-line-work");
  await expect(panel.locator(".answer__reasons")).toContainText("permit:GAS-1");
  await expect(panel.getByRole("link", { name: /GAS-1/ })).toBeVisible();

  // Green: 12 hours from now the seed's permits (11-hour windows) are over,
  // and nothing else reaches the roof access, so hot work there needs
  // nothing at all.
  await page.locator(".ask__pick").nth(1).click();
  const time = page.getByRole("group", { name: "Time" });
  await time.getByRole("radio", { name: "At a time" }).click();
  const later = await page.evaluate(() => {
    const d = new Date(Date.now() + 12 * 3_600_000);
    const p = (n: number) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
  });
  await time.getByLabel("Date and time").fill(later);
  await page.keyboard.press("Escape");
  await expect(room(page, "L3-roof-access")).toHaveClass(/room--green/);
  await expect(room(page, "L3-roof-access")).toHaveAttribute("aria-label", "Level 3 roof access, Allowed");
  await expect(plantRoom).toHaveClass(/room--red/);
});

test("full_permit_life_with_signing", async ({ browser }) => {
  const alice = await contextAs(browser, "alice");
  const page = alice.page;
  await page.getByRole("link", { name: "Permits" }).click();
  await page.getByRole("button", { name: "New permit" }).click();
  await page
    .getByLabel("Permit type")
    .selectOption({ label: "hot work (facility-maintenance/hot-work)" });
  await page.getByLabel("Permit id").fill("HOT-1");
  await page
    .getByRole("combobox", { name: /^Space\b/ })
    .selectOption({ label: "Level 3 roof access" });
  await page.getByRole("button", { name: "Create permit" }).click();
  await page.getByRole("link", { name: "Open HOT-1" }).click();
  await expect(
    page.getByRole("heading", { name: "Hot work in the level 3 roof access" }),
  ).toBeVisible();
  // A draft is on the first step, and only the Request button is offered.
  await expect(currentStep(page)).toContainText("Requested");
  await expect(page.getByRole("button", { name: "Request", exact: true })).toBeVisible();

  // Each signed step shows its statement before the password.
  async function step(p: Page, button: string, statement: string, state: string) {
    await p.getByRole("button", { name: button, exact: true }).click();
    const dialog = await signInDialog(p, statement);
    await expect(dialog).toContainText(`Done. The permit is now ${state}.`);
    await dialog.getByRole("button", { name: "Close" }).click();
    await expect(p.getByRole("dialog")).toHaveCount(0);
  }

  await step(page, "Request", "I request this permit", "requested");
  await expect(currentStep(page)).toContainText("Requested");
  await expect(page.getByRole("button", { name: "Request", exact: true })).toHaveCount(0);

  const bob = await contextAs(browser, "bob");
  await bob.page.goto(`/sites/${SITE}/permits/HOT-1`);
  await step(bob.page, "Approve", "I have assessed the work area", "approved");

  const ivan = await contextAs(browser, "ivan");
  await ivan.page.goto(`/sites/${SITE}/permits/HOT-1`);
  await step(
    ivan.page,
    "Issue",
    "I confirm the area, the controls and the people are ready",
    "active",
  );
  await expect(currentStep(ivan.page)).toContainText("Active");

  // The requester's own window followed along.
  await expect(currentStep(page)).toContainText("Active");
  await Promise.all([alice.context.close(), bob.context.close(), ivan.context.close()]);
});

test("second_window_updates_live", async ({ browser }) => {
  const api = await apiAs("alice");
  await hotWorkPermit(api, "HOT-3", FAR_BOX);
  await api.signOut();

  const watcher = await contextAs(browser, "bob");
  await watcher.page.goto(`/sites/${SITE}/permits/HOT-3`);
  await waitLive(watcher.page);
  await expect(currentStep(watcher.page)).toContainText("Requested");
  await expect(watcher.page.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);

  const actor = await contextAs(browser, "alice");
  await actor.page.goto(`/sites/${SITE}/permits/HOT-3`);
  await actor.page.getByRole("button", { name: "Request", exact: true }).click();
  const dialog = await signInDialog(actor.page, "I request this permit");
  await expect(dialog).toContainText("Done. The permit is now requested.");

  // The other window, untouched, shows the change within 2 s.
  await expect(watcher.page.getByRole("region", { name: "History" })).toContainText(
    "Request permit",
    { timeout: 2_000 },
  );
  await expect(watcher.page.getByRole("button", { name: "Approve", exact: true })).toBeVisible({
    timeout: 2_000,
  });
  await Promise.all([watcher.context.close(), actor.context.close()]);
});

test("check_here_on_phone", async ({ browser }) => {
  const { context, page } = await contextAs(browser, "fiona", {
    viewport: { width: 375, height: 812 },
    isMobile: true,
    hasTouch: true,
  });
  await page.goto(`/sites/${SITE}/check`);
  await waitLive(page);

  await expect(page.getByRole("heading", { name: "Where are you?" })).toBeVisible();
  await assertPhoneLayout(page);
  await page.getByRole("button", { name: "Level 2 plant room" }).click();
  await expect(page.getByRole("heading", { name: "What work?" })).toBeVisible();
  await assertPhoneLayout(page);
  await page.getByRole("button", { name: "Hot work" }).click();

  const panel = page.locator("section.phone-answer");
  await expect(panel.locator(".phone-verdict--red")).toBeVisible();
  await expect(panel.locator(".phone-verdict__word")).toHaveText("No.");
  // The plant room is locked out (the seed's ISO-1): the answer still comes first.
  await expect(page.getByRole("region", { name: "Locked out here" })).toBeVisible();
  await assertVerdictOnScreen(page);
  await expect(panel).toContainText("is not allowed here right now");
  await panel.getByText("Why", { exact: true }).click();
  await expect(panel.locator(".phone-answer__details")).toContainText("gas-line-work");
  await expect(page.getByText("This check is recorded in the site log.")).toBeVisible();
  await assertPhoneLayout(page);
  await context.close();
});

test("concurrent_transition_shows_refusal_and_refreshes", async ({ browser }) => {
  const alice = await apiAs("alice");
  await hotWorkPermit(alice, "HOT-4", FAR_BOX);
  await alice.transitionOk(SITE, "HOT-4", "request");
  await alice.signOut();

  const { context, page } = await contextAs(browser, "bob");
  await page.goto(`/sites/${SITE}/permits/HOT-4`);
  await waitLive(page);
  await page.getByRole("button", { name: "Approve", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("region", { name: "Statement text" })).toBeVisible();

  // Meanwhile the same step is taken elsewhere.
  const other = await apiAs("bob");
  await other.transitionOk(SITE, "HOT-4", "approve");
  await other.signOut();

  await signInDialog(page, "I have assessed the work area");
  await expect(dialog).toContainText("This step is not allowed in the permit's current state.");
  await expect(dialog).toContainText("This refusal is recorded in the site log.");
  await dialog.getByRole("button", { name: "Close" }).click();
  // The screen shows the server's view: approved, no Approve button.
  await expect(currentStep(page)).toContainText("Approved");
  await expect(page.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);
  await context.close();
});

test("close_area_turns_spaces_red", async ({ browser }) => {
  const { context, page } = await contextAs(browser, "bob");
  await waitLive(page);
  await chooseWork(page, "General maintenance");
  const l1 = room(page, "L1-plant-room");
  await expect(l1).toHaveClass(/room--green/);

  // Areas have their own screen, reached from the map.
  await page
    .getByRole("navigation", { name: "Site sections" })
    .getByRole("link", { name: "Areas" })
    .click();
  await expect(page).toHaveURL(new RegExp(`/sites/${SITE}/areas`));
  const form = page.locator("form.areas__form");
  await form.getByLabel("Area id").fill("EVAC-1");
  await form.getByLabel("Label").fill("Plant room evacuated");
  await form
    .getByRole("combobox", { name: /^Space\b/ })
    .selectOption({ label: "Level 1 plant room" });
  await form.getByRole("button", { name: "Close area" }).click();
  await expect(page.locator(".areas__list")).toContainText("Plant room evacuated");

  await page
    .getByRole("navigation", { name: "Site sections" })
    .getByRole("link", { name: "Map" })
    .click();
  // The map remembers its question: still General maintenance (on the default,
  // Hot work, GAS-1 would make the room red and this check vacuous).
  await expect(page.locator(".ask__pick").first()).toHaveText("General maintenance");
  await expect(l1).toHaveClass(/room--red/);
  // The seed's failed gas test left the room's air unsafe: said, not coloured.
  await expect(l1).toHaveAttribute("aria-label", "Level 1 plant room, Not allowed, unsafe air");

  // Reopening asks first, then the space is allowed again.
  await page
    .getByRole("navigation", { name: "Site sections" })
    .getByRole("link", { name: "Areas" })
    .click();
  await page.getByRole("button", { name: "Reopen Plant room evacuated" }).click();
  await page
    .locator(".areas__confirm")
    .getByRole("button", { name: "Reopen", exact: true })
    .click();
  await expect(page.getByText("No areas are closed.")).toBeVisible();
  await page
    .getByRole("navigation", { name: "Site sections" })
    .getByRole("link", { name: "Map" })
    .click();
  // The map remembers its question: still General maintenance (on the default,
  // Hot work, GAS-1 would make the room red and this check vacuous).
  await expect(page.locator(".ask__pick").first()).toHaveText("General maintenance");
  await expect(l1).toHaveClass(/room--green/);
  await context.close();
});

test("stale_feed_greys_map", async ({ browser }) => {
  const { context, page } = await contextAs(browser, "alice");
  await waitLive(page);
  await chooseWork(page, "General maintenance");
  await expect(room(page, "L2-office")).toHaveClass(/room--green/);

  // Cut the live feed: the stream is refused from now on, and the page is
  // reloaded so its open connection goes (the API itself still answers, so
  // the verdicts are fresh but cannot be called current).
  await page.route("**/api/sites/*/stream*", (route) => route.abort());
  const fresh = page.waitForResponse((r) => r.url().includes("/verdict-map") && r.ok());
  await page.reload();
  await fresh;

  await expect(page.locator("button[data-space] .verdict--unknown").first()).toBeVisible({
    timeout: 25_000,
  });
  await expect(page.locator("button[data-space] .verdict--unknown")).toHaveCount(
    await page.locator("button[data-space]").count(),
  );
  await expect(page.locator("button[data-space] .verdict--green")).toHaveCount(0);
  await expect(page.locator("button[data-space] .verdict--red")).toHaveCount(0);
  await expect(space(page, "L2-office")).toContainText("Not current");
  await expect(room(page, "L2-office")).toHaveClass(/room--unknown/);
  await expect(room(page, "L2-office")).toHaveAttribute(
    "aria-label",
    "Level 2 office, Not current",
  );
  await expect(page.locator(".live-banner")).toBeVisible();

  // The feed comes back: colours return.
  await page.unroute("**/api/sites/*/stream*");
  await expect(room(page, "L2-office")).toHaveClass(/room--green/, {
    timeout: 40_000,
  });
  await context.close();
});

test("override_with_countdown_and_report", async ({ browser }) => {
  const alice = await apiAs("alice");
  // On level 3 above the plant room: blocked by GAS-1, out of the reach of
  // the level 1 plant room's unsafe air (which no override covers).
  await hotWorkPermit(alice, "HOT-2", ABOVE_PLANT_ROOM);
  await alice.transitionOk(SITE, "HOT-2", "request");
  await alice.signOut();
  // The area authority's approval is blocked by the gas-line work.
  const bobApi = await apiAs("bob");
  const blocked = await bobApi.transition(SITE, "HOT-2", "approve");
  expect(blocked.event.outcome).toEqual({ result: "error", error: "Blocked" });
  await bobApi.signOut();

  const { context, page } = await contextAs(browser, "olga");
  await page.goto(`/sites/${SITE}/permits/HOT-2`);
  await waitLive(page);
  await page.getByRole("button", { name: "Emergency override" }).click();
  const form = page.getByRole("dialog");
  await form.getByLabel("Reason").fill("Gas valve seized; torch needed to free it");
  await form.getByLabel("Category").selectOption("life-safety");
  await form.getByLabel("Duration (minutes)").fill("30");
  await form.getByRole("button", { name: "Continue to sign" }).click();
  const dialog = await signInDialog(
    page,
    "I override a blocking safety rule for the stated reason",
  );
  await expect(dialog).toContainText("Done. The permit is now active under an emergency override.");
  await dialog.getByRole("button", { name: "Close" }).click();

  const override = page.locator(".permit__override");
  await expect(override).toBeVisible();
  await expect(override).toContainText("life-safety");
  await expect(override).toContainText(/Ends in (29|30) min/);

  // The neighbouring gas-line work is suspended by the system.
  await page.goto(`/sites/${SITE}/permits/GAS-1`);
  await expect(currentStep(page)).toContainText("suspended by the system");
  await context.close();

  // The overrides report (area authority) lists it, in effect.
  const bob = await contextAs(browser, "bob");
  await bob.page.getByRole("link", { name: "Overrides" }).click();
  const row = bob.page.getByRole("row").filter({ hasText: "HOT-2" });
  await expect(row).toContainText("Gas valve seized");
  await expect(row).toContainText("In effect");
  await bob.context.close();
});

test("event_bodies_match_types", async () => {
  // Every event of the run, as the live stream delivers it (replayed from
  // the start), passes the client's type guard for its kind.
  const api = await apiAs("root");
  const site = await api.get(`/api/sites/${SITE}`);
  const head: number = site.seq;
  const controller = new AbortController();
  const res = await fetch(`${baseUrl()}/api/sites/${SITE}/stream?from=0`, {
    headers: {
      Accept: "text/event-stream",
      Authorization: `Bearer ${api.token}`,
    },
    signal: controller.signal,
  });
  expect(res.ok).toBe(true);
  if (res.body === null) throw new Error("the stream has no body");
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  const seen: { seq: number; kind: string; data: unknown }[] = [];
  const deadline = Date.now() + 20_000;
  while ((seen.at(-1)?.seq ?? 0) < head && Date.now() < deadline) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    let end: number;
    while ((end = buffer.indexOf("\n\n")) !== -1) {
      const frame = buffer.slice(0, end);
      buffer = buffer.slice(end + 2);
      const lines = frame.split("\n");
      const id = lines
        .find((l) => l.startsWith("id:"))
        ?.slice(3)
        .trim();
      const kind = lines
        .find((l) => l.startsWith("event:"))
        ?.slice(6)
        .trim();
      const data = lines
        .filter((l) => l.startsWith("data:"))
        .map((l) => l.slice(5).replace(/^ /, ""))
        .join("\n");
      if (id === undefined || kind === undefined || data === "") continue;
      seen.push({ seq: Number(id), kind, data: JSON.parse(data) });
    }
  }
  controller.abort();
  await api.signOut();

  expect(seen.length).toBeGreaterThanOrEqual(head);
  const kinds = new Set(seen.map((e) => e.kind));
  for (const k of [
    "site_created",
    "role_granted",
    "permit_created",
    "permit_transitioned",
    "permit_overridden",
    "area_closed",
    "area_reopened",
    "check_recorded",
    // The seed's isolation of the gas supply, joined by GAS-1.
    "system_defined",
    "isolation_planned",
    "point_locked",
    "isolation_verified",
    "isolation_joined",
    // The seed's gas tests (two passes, one fail).
    "gas_test_recorded",
    // The seed's training records (cara).
    "training_recorded",
  ]) {
    expect(kinds, `the run produced ${k}`).toContain(k);
  }
  const bad = seen.filter(
    (e) =>
      !(EVENT_KINDS as readonly string[]).includes(e.kind) ||
      !isEventOf(e.kind as EventKind, e.data),
  );
  expect(bad.map((e) => `${e.seq} ${e.kind}`)).toEqual([]);
});

test("axe_main_screens", async ({ page, browser }) => {
  async function scan(name: string, on: Page = page) {
    const results = await new AxeBuilder({ page: on })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
      .analyze();
    const serious = results.violations
      .filter((v) => v.impact === "serious" || v.impact === "critical")
      .map(
        (v) =>
          `${name}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ") + " " + (n.any[0]?.message ?? "") + n.html.slice(0, 300)).join(", ")}`,
      );
    expect(serious).toEqual([]);
  }

  await page.goto("/sign-in");
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await scan("sign-in");

  await signIn(page, "bob");
  await waitLive(page);
  await expect(room(page, "L2-plant-room")).toBeVisible();
  await scan("map, plans");

  await page
    .getByRole("navigation", { name: "Site sections" })
    .getByRole("link", { name: "Overview" })
    .click();
  await expect(page).toHaveURL(new RegExp(`/sites/${SITE}$`));
  await expect(page.getByText(/is waiting on you\.|are waiting on you\.|Nothing is waiting on you\./)).toBeVisible();
  await scan("overview");
  await page
    .getByRole("navigation", { name: "Site sections" })
    .getByRole("link", { name: "Map" })
    .click();
  await expect(room(page, "L2-plant-room")).toBeVisible();

  await showView(page, "3D");
  await expect(page.locator(".scene__canvas canvas")).toBeVisible({
    timeout: 20_000,
  });
  await scan("map, 3D");
  await showView(page, "Plans");

  await page.getByRole("link", { name: "Permits" }).click();
  await expect(page.getByRole("table", { name: "Permits" })).toBeVisible();
  await scan("permits");

  await page.getByRole("link", { name: "HOT-1" }).click();
  await expect(page.getByRole("heading", { name: "History" })).toBeVisible();
  await scan("permit detail");

  await page.getByRole("link", { name: "Check here" }).click();
  await page.getByRole("button", { name: "Level 3 roof access" }).click();
  await page.getByRole("button", { name: "Hot work" }).click();
  await expect(page.locator("section.phone-answer")).toBeVisible();
  await scan("check here");

  // The site picker, for a person with two sites (with one, sign-in goes
  // straight to its map). gary is not used by the other tests.
  await addSecondSite("gary", "annex");
  const gary = await browser.newContext({ baseURL: baseUrl() });
  const picker = await gary.newPage();
  await picker.goto("/sign-in");
  await picker.getByLabel("Username").fill("gary");
  await picker.getByLabel("Password", { exact: true }).fill(DEMO_PASSWORD);
  await picker.getByRole("button", { name: "Sign in" }).click();
  await expect(picker.getByRole("heading", { name: "Your sites" })).toBeVisible();
  await expect(picker.getByRole("link", { name: /annex/ })).toBeVisible();
  await scan("site picker", picker);
  await gary.close();
});

test("map_3d_view_loads_and_selects", async ({ page }) => {
  await signIn(page, "alice");
  await waitLive(page);
  await chooseWork(page, "Hot work");

  await showView(page, "3D");
  await expect(page.locator(".scene__canvas canvas")).toBeVisible({
    timeout: 20_000,
  });

  // The list of spaces is the accessible way to pick a room in 3D.
  await space(page, "L2-plant-room").click();
  const panel = page.locator("section.answer");
  await expect(panel.getByRole("heading", { name: "Level 2 plant room" })).toBeVisible();
  await expect(panel.locator(".answer__verdict--red")).toContainText("No, not right now");

  // Back on the plans, the same room is still selected.
  await showView(page, "Plans");
  await expect(room(page, "L2-plant-room")).toHaveAttribute("aria-pressed", "true");
  await expect(panel.getByRole("heading", { name: "Level 2 plant room" })).toBeVisible();
});

test("phone_check_shows_word", async ({ browser }) => {
  const { context, page } = await contextAs(browser, "fiona", {
    viewport: { width: 375, height: 812 },
    isMobile: true,
    hasTouch: true,
  });
  await page.goto(`/sites/${SITE}/check`);
  await waitLive(page);
  await page.getByRole("button", { name: "Level 2 plant room" }).click();
  await page.getByRole("button", { name: "Hot work" }).click();
  await expect(page.locator(".phone-verdict--red .phone-verdict__word")).toHaveText("No.");
  await assertVerdictOnScreen(page);
  // The bottom tab bar is the phone's navigation.
  await expect(page.getByRole("navigation", { name: "Main sections" })).toBeVisible();
  // The phone Overview: the hero headline shows and nothing scrolls sideways.
  await page.goto(`/sites/${SITE}`);
  await waitLive(page);
  await expect(page.getByText(/is waiting on you\.|are waiting on you\.|Nothing is waiting on you\./)).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  // The Overview's targets are 44 px too (hero buttons, "All permits", rows).
  await assertPhoneLayout(page);
  await context.close();
});

// Two server instances share the database (scripts/e2e.sh): a permit
// requested and approved through instance A shows on a map that is open on
// instance B, with no reload. Earlier tests leave other permits about, so
// the proof is the new permit among the answer's reasons for the roof access,
// not a colour. (Only an approved permit takes part in the verdicts.)
test("map_on_b_updates_when_permit_requested_on_a", async ({ browser }) => {
  const b = baseUrlB();
  test.skip(b === undefined, "needs a second instance (PERMO_E2E_BASE_URL_B, set by scripts/e2e.sh)");

  const watcher = await contextAs(browser, "fiona", { baseURL: b });
  const { page } = watcher;
  await waitLive(page);
  await chooseWork(page, "Hot work");
  await space(page, "L3-roof-access").click();
  const panel = page.locator("section.answer");
  await expect(panel.getByRole("heading", { name: "Level 3 roof access" })).toBeVisible();
  await expect(panel).not.toContainText("HOT-MULTI");

  // Hot work over the roof access, requested and approved through A's API.
  const alice = await apiAs("alice");
  await hotWorkPermit(alice, "HOT-MULTI", await spaceShape(alice, "L3-roof-access"));
  await alice.transitionOk(SITE, "HOT-MULTI", "request");
  await alice.signOut();
  const bob = await apiAs("bob");
  await bob.transitionOk(SITE, "HOT-MULTI", "approve");
  await bob.signOut();

  // B's open map changes by itself: the new permit is now a reason.
  await expect(panel).toContainText("HOT-MULTI", { timeout: 10_000 });
  await watcher.context.close();
});

// Isolations, end to end (isolations design §5, §7): an isolation authority
// plans, locks point by point and verifies an isolation of LV board 2 on the
// Isolations screen; electrical work needing LV-2 isolated cannot be issued
// until its holder joins it; the map marks the spaces LV-2 serves locked out
// (padlock and hatch, never a verdict colour); and a fire watch on a phone
// reports the isolation lost from "check here", which suspends the work.
// Last in the file: LV-2 stays locked out afterwards (a lost isolation holds).
test("isolation_lockout_join_issue_and_report_lost", async ({ browser }) => {
  test.setTimeout(150_000);
  // Guard: this test must run last and on a site where LV-2 is not yet held
  // (earlier tests' labels assume it); a reorder or a changed seed fails here.
  const before = await apiAs("bob");
  const lv2 = (await before.isolations(SITE)).systems.find((s: { id: string }) => s.id === "LV-2");
  await before.signOut();
  expect(lv2, "the seed defines LV-2").toBeDefined();
  expect(lv2.held_by, "LV-2 is not locked out before this test").toEqual([]);
  // Electrical work at the roof access, needing LV-2 isolated: requested and
  // approved through the API (Request needs a system named isolated).
  const aliceApi = await apiAs("alice");
  const now = Date.now();
  await aliceApi.createPermit(SITE, {
    permit: "ELEC-1",
    permitType: `${PACK_ID}/electrical-work`,
    holder: aliceApi.actor,
    volume: await spaceShape(aliceApi, "L3-roof-access"),
    start: now,
    end: now + 4 * 3_600_000,
    systems: [{ system: "LV-2", need: "isolated" }],
  });
  await aliceApi.transitionOk(SITE, "ELEC-1", "request");
  await aliceApi.signOut();
  const bobApi = await apiAs("bob");
  await bobApi.transitionOk(SITE, "ELEC-1", "approve");
  await bobApi.signOut();

  /** Clicks `button`, signs `statement` and closes the dialog on its outcome. */
  async function signed(p: Page, button: ReturnType<Page["getByRole"]>, statement: string, outcome = "Done") {
    await button.click();
    const dialog = await signInDialog(p, statement);
    await expect(dialog).toContainText(outcome);
    await dialog.getByRole("button", { name: "Close" }).click();
    await expect(p.getByRole("dialog")).toHaveCount(0);
  }

  // The Isolations screen: the seed's ISO-1 holds the gas supply for GAS-1.
  const iris = await contextAs(browser, "iris");
  const ip = iris.page;
  await waitLive(ip);
  await ip.getByRole("navigation", { name: "Site sections" }).getByRole("link", { name: "Isolations" }).click();
  await expect(ip).toHaveURL(new RegExp(`/sites/${SITE}/isolations`));
  const systems = ip.getByRole("region", { name: "Systems", exact: true });
  await expect(systems.getByRole("listitem").filter({ hasText: "Gas supply L2" }).first()).toContainText("Locked out under ISO-1");
  await expect(systems.getByRole("listitem").filter({ hasText: "LV board 2" }).first()).toContainText("Not locked out");
  const iso1 = ip.getByRole("region", { name: "Certificate ISO-1" });
  await expect(iso1).toContainText("Verified");
  await expect(iso1.getByRole("link", { name: /GAS-1/ })).toBeVisible();
  const axe = await new AxeBuilder({ page: ip }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]).analyze();
  expect(
    axe.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => `isolations: ${v.id}`),
  ).toEqual([]);

  // Plan ISO-2 over LV-2, lock each point (its own signature), verify.
  const plan = ip.locator("form").filter({ has: ip.getByRole("heading", { name: "Plan an isolation" }) });
  await plan.getByLabel("Isolation id").fill("ISO-2");
  await plan.getByRole("checkbox", { name: "LV board 2" }).click();
  await signed(ip, plan.getByRole("button", { name: "Continue to sign" }), "I plan this isolation");
  const iso2 = ip.getByRole("region", { name: "Certificate ISO-2" });
  await expect(iso2).toContainText("Draft");
  await signed(ip, iso2.getByRole("button", { name: "Lock Breaker 2.4" }), "I have locked and tagged this isolation point");
  await signed(ip, iso2.getByRole("button", { name: "Lock Breaker 2.5" }), "I have locked and tagged this isolation point");
  await expect(iso2.getByText("Not locked", { exact: true })).toHaveCount(0);
  await signed(ip, iso2.getByRole("button", { name: "Verify isolation ISO-2" }), "I have tested that the system is isolated");
  await expect(iso2).toContainText("Verified");
  await expect(systems.getByRole("listitem").filter({ hasText: "LV board 2" }).first()).toContainText("Locked out under ISO-2");
  await iris.context.close();

  // The issuer is told why Issue would be refused: ELEC-1 has not joined.
  const ivan = await contextAs(browser, "ivan");
  await ivan.page.goto(`/sites/${SITE}/permits/ELEC-1`);
  await waitLive(ivan.page);
  const gate = ivan.page.getByText(/Issue is refused until every system the work needs isolated .* Missing: LV board 2\./);
  await expect(gate).toBeVisible();

  // The holder joins ISO-2 from the permit (one signed step).
  const alice = await contextAs(browser, "alice");
  await alice.page.goto(`/sites/${SITE}/permits/ELEC-1`);
  const card = alice.page.getByRole("region", { name: "Isolation", exact: true });
  await expect(card).toContainText("Isolation missing");
  await signed(alice.page, card.getByRole("button", { name: "Join isolation ISO-2" }), "I have read this isolation and I join it");
  await expect(card).toContainText("Isolated under ISO-2");

  // Now Issue goes through.
  await expect(gate).toHaveCount(0);
  await signed(
    ivan.page,
    ivan.page.getByRole("button", { name: "Issue", exact: true }),
    "I confirm the area, the controls and the people are ready",
    "Done. The permit is now active.",
  );
  await expect(currentStep(ivan.page)).toContainText("Active");
  await ivan.context.close();

  // The map marks every space LV-2 serves locked out: in words for assistive
  // technology, a padlock and hatch (aria-hidden) on the sheet.
  await alice.page.goto(`/sites/${SITE}/map`);
  await waitLive(alice.page);
  await expect(room(alice.page, "L2-office")).toHaveAttribute("aria-label", /, locked out$/);
  await expect(alice.page.locator('g.plan__lockout[data-space="L2-office"]')).toHaveCount(1);
  await expect(space(alice.page, "L2-office")).toContainText("Locked out");
  await expect(room(alice.page, "L1-plant-room")).not.toHaveAttribute("aria-label", /locked out/);
  await alice.context.close();

  // A fire watch at the roof access finds a breaker closed: two steps from
  // "check here" to the signature. The report suspends ELEC-1. (fiona's fire
  // watch training has expired: reporting a lost isolation needs none.)
  const fiona = await contextAs(browser, "fiona", {
    viewport: { width: 375, height: 812 },
    isMobile: true,
    hasTouch: true,
  });
  const fp = fiona.page;
  await fp.goto(`/sites/${SITE}/check`);
  await waitLive(fp);
  await fp.getByRole("button", { name: "Level 3 roof access" }).click();
  const here = fp.getByRole("region", { name: "Locked out here" });
  await expect(here).toContainText("LV board 2");
  await expect(here).toContainText("Locked out under ISO-2");
  await assertPhoneLayout(fp);
  await here.getByRole("button", { name: "Report lost isolation ISO-2" }).click();
  await here.getByLabel("What did you find?").fill("Breaker 2.4 found closed, tag missing");
  await signed(fp, here.getByRole("button", { name: "Continue to sign" }), "I report that this isolation can no longer be relied on");
  await expect(here).toContainText("An isolation here was reported lost.");
  await expect(here).toContainText("ISO-2 (reported lost)");
  await assertPhoneLayout(fp);
  // Checking work here now: the answer comes before the (now longer) card.
  await fp.getByRole("button", { name: "Hot work" }).click();
  await expect(fp.locator("section.phone-answer")).toBeVisible();
  await assertVerdictOnScreen(fp);
  // The plant room is held twice now (ISO-1 on the gas supply, ISO-2 on LV
  // board 2): the longest card of the run, and still the verdict comes first.
  await fp.goto(`/sites/${SITE}/check`);
  await fp.getByRole("button", { name: "Level 2 plant room" }).click();
  await fp.getByRole("button", { name: "Hot work" }).click();
  await expect(fp.getByRole("region", { name: "Locked out here" })).toContainText("Locked out under ISO-1");
  await expect(fp.getByRole("region", { name: "Locked out here" })).toContainText("ISO-2 (reported lost)");
  await assertVerdictOnScreen(fp);

  await fp.goto(`/sites/${SITE}/permits/ELEC-1`);
  await expect(currentStep(fp)).toContainText("suspended by the system");
  await expect(fp.getByRole("region", { name: "Isolation", exact: true })).toContainText("reported lost");
  await fiona.context.close();
});

// Gas tests, end to end (gas tests design §5, §7): the map marks the seed's
// unsafe air in the level 1 plant room (a gas symbol and wavy lines, never a
// verdict colour; said in words for assistive technology); the Gas tests
// screen lists every space's air; a fire watch on a phone reports gas from
// "check here" (the answer first, "Air here" below it), which suspends the
// seed's confined-space entry CSE-1; a second confined-space entry cannot be
// issued until gary's passing test of the space, recorded on the Gas tests
// screen (an out-of-limit reading is flagged before signing), clears it.
// After the isolation test: its labels assume no unsafe air at the roof access.
test("gas_report_suspends_and_test_clears_for_issue", async ({ browser }) => {
  test.setTimeout(150_000);
  /** Clicks `button`, signs `statement` and closes the dialog on its outcome. */
  async function signed(p: Page, button: ReturnType<Page["getByRole"]>, statement: string, outcome = "Done") {
    await button.click();
    const dialog = await signInDialog(p, statement);
    await expect(dialog).toContainText(outcome);
    await dialog.getByRole("button", { name: "Close" }).click();
    await expect(p.getByRole("dialog")).toHaveCount(0);
  }

  // A second confined-space entry at the roof access, requested and approved
  // through the API (the seed's pass still clears the space).
  const aliceApi = await apiAs("alice");
  const now = Date.now();
  await aliceApi.createPermit(SITE, {
    permit: "CSE-2",
    permitType: `${PACK_ID}/confined-space-entry`,
    holder: aliceApi.actor,
    volume: await spaceShape(aliceApi, "L3-roof-access"),
    start: now,
    end: now + 4 * 3_600_000,
  });
  await aliceApi.transitionOk(SITE, "CSE-2", "request");
  await aliceApi.signOut();
  const bobApi = await apiAs("bob");
  await bobApi.transitionOk(SITE, "CSE-2", "approve");
  await bobApi.signOut();

  // The map: the level 1 plant room's air is unsafe (the seed's failed test).
  const alice = await contextAs(browser, "alice");
  await waitLive(alice.page);
  await chooseWork(alice.page, "General maintenance");
  await expect(room(alice.page, "L1-plant-room")).toHaveAttribute("aria-label", /, unsafe air$/);
  await expect(alice.page.locator('g.plan__unsafe[data-space="L1-plant-room"]')).toHaveCount(1);
  await expect(space(alice.page, "L1-plant-room")).toContainText("Unsafe air");
  await expect(alice.page.locator('g.plan__unsafe[data-space="L3-roof-access"]')).toHaveCount(0);
  // Unsafe air is never a verdict colour: general maintenance is not sensitive
  // to a flammable atmosphere, so the room stays green under the marking.
  await expect(room(alice.page, "L1-plant-room")).toHaveClass(/room--green/);

  // The Gas tests screen: every leaf space's air and the tests behind it.
  // gary has two sites since the axe test (the annex): the picker first.
  const garyContext = await browser.newContext({ baseURL: baseUrl() });
  const gp = await garyContext.newPage();
  await gp.goto("/sign-in");
  await gp.getByLabel("Username").fill("gary");
  await gp.getByLabel("Password", { exact: true }).fill(DEMO_PASSWORD);
  await gp.getByRole("button", { name: "Sign in" }).click();
  await expect(gp.getByRole("heading", { name: "Your sites" })).toBeVisible();
  await gp.goto(`/sites/${SITE}/map`);
  await waitLive(gp);
  await gp.getByRole("navigation", { name: "Site sections" }).getByRole("link", { name: "Gas tests" }).click();
  await expect(gp).toHaveURL(new RegExp(`/sites/${SITE}/gas`));
  const spaces = gp.getByRole("region", { name: "Spaces", exact: true });
  const row = (name: string) => spaces.getByRole("listitem").filter({ hasText: name });
  await expect(row("Level 1 plant room")).toContainText("Unsafe air: Flammable gas");
  await expect(row("Level 3 roof access")).toContainText("Clear until");
  await expect(row("Level 2 office")).toContainText("Never tested");
  const axe = await new AxeBuilder({ page: gp }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]).analyze();
  expect(
    axe.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => `gas tests: ${v.id}`),
  ).toEqual([]);

  // fiona's fire watch training expired last month (the seed), so her one
  // role can't be used; reporting gas makes the site safer and needs no
  // training, so she still reports below (SR-CMP-003).
  const fionaApi = await apiAs("fiona");
  const fionaView = await fionaApi.people(SITE);
  const fionaRow = fionaView.people.find((p: { actor: string }) => p.actor === fionaApi.actor);
  expect(fionaRow.roles).toEqual([{ role: "fire-watch", usable: false, missing: ["fire-watch"] }]);
  await fionaApi.signOut();

  // A fire watch at the roof access on a phone: the answer first, "Air here"
  // below it, and "Report gas" two steps from the signature.
  const fiona = await contextAs(browser, "fiona", {
    viewport: { width: 375, height: 812 },
    isMobile: true,
    hasTouch: true,
  });
  const fp = fiona.page;
  await fp.goto(`/sites/${SITE}/check`);
  await waitLive(fp);
  await fp.getByRole("button", { name: "Level 3 roof access" }).click();
  await fp.getByRole("button", { name: "Confined space entry" }).click();
  // Allowed (with controls: HOT-1's hot work is at the roof access too).
  await expect(fp.locator(".phone-verdict__word")).toHaveText(/^Yes/);
  const air = fp.getByRole("region", { name: "Air here" });
  await expect(air).toContainText("Clear until");
  await assertAirBelowVerdict(fp);
  await assertPhoneLayout(fp);
  await air.getByRole("button", { name: "Report gas" }).click();
  const report = air.getByRole("form", { name: "Report gas" });
  await report.getByLabel("Hydrogen sulphide").check();
  await report.getByLabel("What did you notice?").fill("Smell of rotten eggs by the hatch");
  await signed(
    fp,
    report.getByRole("button", { name: "Continue to sign" }),
    "I report that I smelled, saw or measured gas in this space",
  );
  await expect(air).toContainText("Unsafe air: Hydrogen sulphide");
  await assertPhoneLayout(fp);
  // Checking again: the work is not allowed now, and the answer still comes first.
  await fp.getByRole("button", { name: "Check again" }).click();
  await expect(fp.locator(".phone-verdict__word")).toHaveText("No.");
  await assertAirBelowVerdict(fp);
  // The report suspended the confined-space entry relying on the old pass.
  await fp.goto(`/sites/${SITE}/permits/CSE-1`);
  await expect(currentStep(fp)).toContainText("suspended by the system");
  await fiona.context.close();

  // The map marks the roof access too now.
  await expect(alice.page.locator('g.plan__unsafe[data-space="L3-roof-access"]')).toHaveCount(1);
  await expect(room(alice.page, "L3-roof-access")).toHaveAttribute("aria-label", /, unsafe air$/);

  // The issuer is told why Issue would be refused: no passing test covers the space.
  const ivan = await contextAs(browser, "ivan");
  await ivan.page.goto(`/sites/${SITE}/permits/CSE-2`);
  await waitLive(ivan.page);
  const gate = ivan.page.getByText(
    "Issue is refused until a passing gas test covers every space of the work. Not covered: Level 3 roof access.",
  );
  await expect(gate).toBeVisible();

  // gary tests the roof access: an out-of-limit reading is flagged before
  // signing; corrected, the test passes and clears the space.
  await expect(row("Level 3 roof access")).toContainText("Unsafe air: Hydrogen sulphide");
  const form = gp.getByRole("form", { name: "Record gas test" });
  await form.getByLabel("Space").selectOption({ label: "Level 3 roof access" });
  await form.getByLabel("Instrument").fill("Detector GD-7, serial 4411");
  await form.getByLabel("Oxygen (% vol)").fill("20.9");
  await form.getByLabel("Flammable gas (% LEL)").fill("14");
  await expect(form).toContainText("Out of limit: the safe range is below 10 % LEL.");
  await form.getByLabel("Flammable gas (% LEL)").fill("0");
  await expect(form).not.toContainText("Out of limit");
  await form.getByLabel("Hydrogen sulphide (ppm)").fill("0");
  await form.getByLabel("Carbon monoxide (ppm)").fill("0");
  await signed(
    gp,
    form.getByRole("button", { name: "Continue to sign" }),
    "I tested the air in these spaces myself with a calibrated instrument",
  );
  await expect(gp.getByText(/^GT-\d+: Pass$/)).toBeVisible();
  await expect(row("Level 3 roof access")).toContainText("Clear until");
  await garyContext.close();

  // Now Issue goes through, on the new test's evidence.
  await expect(gate).toHaveCount(0);
  await signed(
    ivan.page,
    ivan.page.getByRole("button", { name: "Issue", exact: true }),
    "I confirm the area, the controls and the people are ready",
    "Done. The permit is now active.",
  );
  await expect(currentStep(ivan.page)).toContainText("Active");
  await ivan.context.close();

  // The pass cleared the roof access's marking.
  await expect(alice.page.locator('g.plan__unsafe[data-space="L3-roof-access"]')).toHaveCount(0);
  await alice.context.close();
});

// Training, end to end (competency design §5.2, §5.3, §7): cara's People
// screen shows fiona's expired fire watch (her role can't be used, the
// course named); cara withdraws gary's gas testing there; gary, lapsed, is
// refused a passing gas test with the reason in plain words naming the
// course; cara records his renewed training on the People screen and his
// pass goes through. Last: it leaves gary with a renewed record.
// The refused lapsed action here is a withdrawal, not an expiry: fiona, the
// seed's expired person, is offered no step her fire-watch role gates (the
// server lists only what usable roles allow), and an expired record added
// for gary would not outrank his current one. Expiry refusals are covered by
// the runtime tests (sr_cmp_001, sr_cmp_002) and the Vitest
// refusal_names_the_expired_course.
test("training_recorded_on_people_screen_and_lapse_refused", async ({ browser }) => {
  test.setTimeout(150_000);
  /** Clicks `button`, signs `statement` and closes the dialog on its outcome. */
  async function signed(p: Page, button: ReturnType<Page["getByRole"]>, statement: string, outcome = "Done") {
    await button.click();
    const dialog = await signInDialog(p, statement);
    await expect(dialog).toContainText(outcome);
    await dialog.getByRole("button", { name: "Close" }).click();
    await expect(p.getByRole("dialog")).toHaveCount(0);
  }

  // cara's People screen: every person's roles and training.
  const cara = await contextAs(browser, "cara");
  const cp = cara.page;
  await waitLive(cp);
  await cp.getByRole("navigation", { name: "Site sections" }).getByRole("link", { name: "People" }).click();
  await expect(cp).toHaveURL(new RegExp(`/sites/${SITE}/people`));
  const card = (name: string) => cp.getByRole("region", { name, exact: true });
  // fiona's fire watch expired on the 9th of last month (the seed).
  const fiona = card("Fiona (fire watch)");
  await expect(fiona).toContainText("fire watch (can't be used)");
  await expect(fiona).toContainText("Missing for fire watch: Fire watch");
  await expect(fiona).toContainText(/Expired on 9 [A-Z][a-z]+ \d{4}/);
  const gary = card("Gary (gas tester)");
  await expect(gary).toContainText(/Current until \d{1,2} [A-Z][a-z]+ \d{4}/);
  const axe = await new AxeBuilder({ page: cp }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]).analyze();
  expect(
    axe.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => `people: ${v.id}`),
  ).toEqual([]);

  // cara withdraws gary's gas testing (a reason, then the signature).
  await gary.getByRole("button", { name: /^Withdraw training TR-\d+$/ }).click();
  const withdraw = cp.getByRole("form", { name: "Withdraw training", exact: true });
  await withdraw.getByLabel("Why is it withdrawn?").fill("Detector misread at the last bump test; retraining booked");
  await signed(
    cp,
    withdraw.getByRole("button", { name: "Continue to sign" }),
    "I withdraw this training record",
  );
  await expect(gary).toContainText(/Withdrawn on \d{1,2} [A-Z][a-z]+ \d{4}/);
  await expect(gary).toContainText("gas tester (can't be used)");
  await expect(gary).toContainText("Missing for gas tester: Gas testing");

  // gary (two sites since the axe test: the picker first) records a passing
  // test of the level 2 office: refused, the course named in plain words.
  const garyContext = await browser.newContext({ baseURL: baseUrl() });
  const gp = await garyContext.newPage();
  await gp.goto("/sign-in");
  await gp.getByLabel("Username").fill("gary");
  await gp.getByLabel("Password", { exact: true }).fill(DEMO_PASSWORD);
  await gp.getByRole("button", { name: "Sign in" }).click();
  await expect(gp.getByRole("heading", { name: "Your sites" })).toBeVisible();
  await gp.goto(`/sites/${SITE}/gas`);
  await waitLive(gp);
  const form = gp.getByRole("form", { name: "Record gas test" });
  async function passOfTheOffice() {
    await form.getByLabel("Space").selectOption({ label: "Level 2 office" });
    await form.getByLabel("Instrument").fill("Detector GD-7, serial 4411");
    await form.getByLabel("Oxygen (% vol)").fill("20.9");
    await form.getByLabel("Flammable gas (% LEL)").fill("0");
    await form.getByLabel("Hydrogen sulphide (ppm)").fill("0");
    await form.getByLabel("Carbon monoxide (ppm)").fill("0");
    await form.getByRole("button", { name: "Continue to sign" }).click();
    return signInDialog(gp, "I tested the air in these spaces myself with a calibrated instrument");
  }
  const refused = await passOfTheOffice();
  await expect(refused).toContainText("Not allowed: your training for this role is not current.");
  await expect(refused).toContainText(/Your gas testing training was withdrawn on \d{1,2} [A-Z][a-z]+ \d{4}/);
  await expect(refused).toContainText("Needed for the gas tester role.");
  await expect(refused).toContainText("This refusal is recorded in the site log.");
  await refused.getByRole("button", { name: "Close" }).click();
  await expect(gp.getByRole("dialog")).toHaveCount(0);

  // cara records gary's renewed gas testing on the People screen: passed
  // today, the last day defaulting to the course's 36 months.
  const record = cp.getByRole("form", { name: "Record training", exact: true });
  await record.getByLabel("Person").selectOption({ label: "Gary (gas tester)" });
  await record.getByLabel("Course").selectOption({ label: "Gas testing" });
  await expect(record).toContainText(/The course allows up to \d{1,2} [A-Z][a-z]+ \d{4}\./);
  await record.getByLabel("Certificate reference").fill("GT-2026-0977");
  await signed(
    cp,
    record.getByRole("button", { name: "Continue to sign" }),
    "I confirm this person passed this course on the date shown",
  );
  await expect(gary.getByRole("listitem").filter({ hasText: "Certificate GT-2026-0977" })).toContainText(
    /Current until \d{1,2} [A-Z][a-z]+ \d{4}/,
  );
  await expect(gary).not.toContainText("can't be used");
  await cara.context.close();

  // Now gary's pass goes through.
  const ok = await passOfTheOffice();
  await expect(ok).toContainText("Done");
  await ok.getByRole("button", { name: "Close" }).click();
  await expect(gp.getByText(/^GT-\d+: Pass$/)).toBeVisible();
  await garyContext.close();
});

// Help in the browser (help design §7.5). fiona's fire-watch course expired
// last month (the seed), so the server refuses her confirmation of a fire
// watch, but it never offers her that button (it lists only what usable roles
// allow). The permit view she is shown is therefore given the button here
// (the one thing faked); the refusal is the real server's, from the real
// signing flow. Last in the file: it adds HOT-HELP, over the roof access.
async function axeClean(page: Page, name: string) {
  const results = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]).analyze();
  expect(
    results.violations
      .filter((v) => v.impact === "serious" || v.impact === "critical")
      .map((v) => `${name}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`),
  ).toEqual([]);
}

/** Opens HOT-HELP as fiona, confirms the fire watch and returns the refusal's dialog. */
async function fionaRefused(page: Page) {
  await page.route(
    (url) => url.pathname === `/api/sites/${SITE}/permits/HOT-HELP`,
    async (route) => {
      if (route.request().method() !== "GET") return route.continue();
      const response = await route.fetch();
      const body = await response.json();
      await route.fulfill({ response, json: { ...body, can_confirm: ["fire-watch"] } });
    },
  );
  await page.goto(`/sites/${SITE}/permits/HOT-HELP`);
  await waitLive(page);
  await page.getByRole("button", { name: "Confirm fire-watch" }).click();
  const dialog = await signInDialog(page, "I have checked in person that this control is in place and working.");
  await expect(dialog).toContainText("Not allowed: your training for this role is not current.");
  return dialog;
}

test("help_why_sheet_for_refused_fire_watch_and_search", async ({ browser }) => {
  test.setTimeout(150_000);
  const alice = await apiAs("alice");
  await hotWorkPermit(alice, "HOT-HELP", await spaceShape(alice, "L3-roof-access"));
  await alice.transitionOk(SITE, "HOT-HELP", "request");
  await alice.signOut();
  const bob = await apiAs("bob");
  await bob.transitionOk(SITE, "HOT-HELP", "approve");
  await bob.signOut();

  // The refusal, then Why?: the sheet's lines, the answer, "Open in Help".
  const fiona = await contextAs(browser, "fiona");
  const fp = fiona.page;
  const refused = await fionaRefused(fp);
  const why = refused.getByRole("button", { name: "Why?" });
  await why.click();
  const sheet = fp.getByRole("dialog", { name: "Help" });
  await expect(sheet).toBeVisible();
  const facts = sheet.getByRole("region", { name: "What this screen says" });
  await expect(facts).toContainText(/fire watch training expired on 9 [A-Z][a-z]+ \d{4}/i);
  await expect(sheet.getByRole("heading", { name: /training is not current/ })).toBeVisible();
  await expect(sheet).toContainText("Where you hold the role for it, you can still suspend work");
  await expect(sheet).toContainText("never sign under someone else's name");
  await expect(sheet.getByRole("link", { name: "Open in Help" })).toBeVisible();
  await axeClean(fp, "why sheet, desktop");

  // Escape closes only the help sheet: the refusal stays, and focus is back on Why?.
  await fp.keyboard.press("Escape");
  await expect(sheet).toHaveCount(0);
  await expect(refused).toBeVisible();
  await expect(refused).toContainText("Not allowed: your training for this role is not current.");
  await expect(why).toBeFocused();

  // "Open in Help" goes to the full answer.
  await why.click();
  await fp.getByRole("dialog", { name: "Help" }).getByRole("link", { name: "Open in Help" }).click();
  await expect(fp).toHaveURL(new RegExp(`/sites/${SITE}/help/training-not-current$`));
  await fiona.context.close();

  // The same sheet on a phone.
  const phone = await contextAs(browser, "fiona", {
    viewport: { width: 375, height: 812 },
    isMobile: true,
    hasTouch: true,
  });
  const refusedOnPhone = await fionaRefused(phone.page);
  await refusedOnPhone.getByRole("button", { name: "Why?" }).click();
  await expect(phone.page.getByRole("dialog", { name: "Help" })).toBeVisible();
  await axeClean(phone.page, "why sheet, 375 px");
  await phone.context.close();

  // Search finds the gas article; the Help screen is axe-clean at both widths.
  const ivan = await contextAs(browser, "ivan");
  const ip = ivan.page;
  await ip.getByRole("navigation", { name: "Site sections" }).getByRole("link", { name: "Help" }).click();
  await expect(ip).toHaveURL(new RegExp(`/sites/${SITE}/help$`));
  await axeClean(ip, "help, desktop");
  await ip.getByLabel("Search help").fill("unsafe floor");
  const results = ip.getByRole("list", { name: "Search results" });
  await results.getByRole("link").first().click();
  await expect(ip).toHaveURL(new RegExp(`/sites/${SITE}/help/unsafe-floor$`));
  await expect(ip.getByRole("heading", { level: 1 })).toBeVisible();
  await axeClean(ip, "help article, desktop");
  await ivan.context.close();

  const small = await contextAs(browser, "ivan", { viewport: { width: 375, height: 812 }, isMobile: true, hasTouch: true });
  await small.page.goto(`/sites/${SITE}/help`);
  await expect(small.page.getByLabel("Search help")).toBeVisible();
  await axeClean(small.page, "help, 375 px");
  await small.context.close();
});
