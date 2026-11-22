// The web UI against a real server and database (scripts/e2e.sh). The demo
// seed has GAS-1 (gas-line work) active in the level 2 plant room. Tests run
// in this order and share the site; each makes its own permits.

import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";

import { EVENT_KINDS, isEventOf, type EventKind } from "../src/api/events";
import {
  FAR_BOX,
  SITE,
  apiAs,
  baseUrl,
  contextAs,
  expect,
  hotWorkPermit,
  signIn,
  signInDialog,
  spaceShape,
  test,
  waitLive,
} from "./fixtures";

const space = (page: Page, id: string) => page.locator(`button[data-space="${id}"]`);

async function chooseWork(page: Page, name: string) {
  await page.getByLabel("Work type").selectOption({ label: name });
}

test("sr_web_002_map_shows_red_with_reasons", async ({ page }) => {
  await signIn(page, "alice");
  await waitLive(page);
  await chooseWork(page, "Hot work");

  const plantRoom = space(page, "L2-plant-room");
  await expect(plantRoom.locator(".verdict--red")).toBeVisible();
  await expect(plantRoom).toContainText("Not allowed");
  // A space out of the gas-line work's reach stays green.
  await expect(space(page, "L3-roof-access").locator(".verdict--green")).toBeVisible();

  await plantRoom.click();
  const panel = page.locator("section.decision");
  await expect(panel.getByRole("heading", { name: "Level 2 plant room" })).toBeVisible();
  await expect(panel.locator(".verdict--red")).toBeVisible();
  await expect(panel.locator(".decision__reasons")).toContainText("gas-line-work");
  await expect(panel.locator(".decision__reasons")).toContainText("permit:GAS-1");
  await expect(panel.getByRole("link", { name: "GAS-1" })).toBeVisible();
});

test("full_permit_life_with_signing", async ({ browser }) => {
  const alice = await contextAs(browser, "alice");
  const page = alice.page;
  await page.getByRole("link", { name: "Permits" }).click();
  await page.getByRole("button", { name: "New permit" }).click();
  await page.getByLabel("Permit type").selectOption({ label: "hot work (facility-maintenance/hot-work)" });
  await page.getByLabel("Permit id").fill("HOT-1");
  await page.getByRole("combobox", { name: /^Space\b/ }).selectOption({ label: "Level 3 roof access" });
  await page.getByRole("button", { name: "Create permit" }).click();
  await page.getByRole("link", { name: "Open HOT-1" }).click();
  await expect(page.getByRole("heading", { name: "Permit HOT-1" })).toBeVisible();
  await expect(page.locator(".facts")).toContainText("Draft");

  // Each signed step shows its statement before the password.
  async function step(p: Page, button: string, statement: string, state: string) {
    await p.getByRole("button", { name: button, exact: true }).click();
    const dialog = await signInDialog(p, statement);
    await expect(dialog).toContainText(`Done. The permit is now ${state}.`);
    await dialog.getByRole("button", { name: "Close" }).click();
    await expect(p.getByRole("dialog")).toHaveCount(0);
  }

  await step(page, "Request", "I request this permit", "requested");
  await expect(page.locator(".facts")).toContainText("Requested");

  const bob = await contextAs(browser, "bob");
  await bob.page.goto(`/sites/${SITE}/permits/HOT-1`);
  await step(bob.page, "Approve", "I have assessed the work area", "approved");

  const ivan = await contextAs(browser, "ivan");
  await ivan.page.goto(`/sites/${SITE}/permits/HOT-1`);
  await step(ivan.page, "Issue", "I confirm the area, the controls and the people are ready", "active");
  await expect(ivan.page.locator(".facts")).toContainText("Active");

  // The requester's own window followed along.
  await expect(page.locator(".facts")).toContainText("Active");
  await Promise.all([alice.context.close(), bob.context.close(), ivan.context.close()]);
});

test("second_window_updates_live", async ({ browser }) => {
  const api = await apiAs("alice");
  await hotWorkPermit(api, "HOT-3", FAR_BOX);
  await api.signOut();

  const watcher = await contextAs(browser, "bob");
  await watcher.page.goto(`/sites/${SITE}/permits/HOT-3`);
  await waitLive(watcher.page);
  await expect(watcher.page.locator(".facts")).toContainText("Draft");

  const actor = await contextAs(browser, "alice");
  await actor.page.goto(`/sites/${SITE}/permits/HOT-3`);
  await actor.page.getByRole("button", { name: "Request", exact: true }).click();
  const dialog = await signInDialog(actor.page, "I request this permit");
  await expect(dialog).toContainText("Done. The permit is now requested.");

  // The other window, untouched, shows the change within 2 s.
  await expect(watcher.page.locator(".facts")).toContainText("Requested", { timeout: 2_000 });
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

  async function assertPhoneLayout() {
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
          out.push(`${target.tagName.toLowerCase()} "${(target.textContent ?? "").trim().slice(0, 30)}" ${Math.round(r.width)}×${Math.round(r.height)}`);
        }
      }
      return out;
    });
    expect(small, "controls smaller than 44 × 44 px").toEqual([]);
  }

  await expect(page.getByRole("heading", { name: "Where are you?" })).toBeVisible();
  await assertPhoneLayout();
  await page.getByRole("button", { name: "Level 2 plant room" }).click();
  await expect(page.getByRole("heading", { name: "What work?" })).toBeVisible();
  await assertPhoneLayout();
  await page.getByRole("button", { name: "Hot work" }).click();

  const panel = page.locator("section.decision");
  await expect(panel.locator(".verdict--red")).toBeVisible();
  await expect(panel).toContainText("Not allowed");
  await expect(panel.locator(".decision__reasons")).toContainText("gas-line-work");
  await expect(page.getByText("This check is recorded in the site log.")).toBeVisible();
  await assertPhoneLayout();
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
  await expect(page.locator(".facts")).toContainText("Approved");
  await expect(page.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);
  await context.close();
});

test("close_area_turns_spaces_red", async ({ browser }) => {
  const { context, page } = await contextAs(browser, "bob");
  await waitLive(page);
  await chooseWork(page, "General maintenance");
  const room = space(page, "L1-plant-room");
  await expect(room.locator(".verdict--green")).toBeVisible();

  const form = page.locator("form.areas__form");
  await form.getByLabel("Area id").fill("EVAC-1");
  await form.getByLabel("Label").fill("Plant room evacuated");
  await form.getByRole("combobox", { name: /^Space\b/ }).selectOption({ label: "Level 1 plant room" });
  await form.getByRole("button", { name: "Close area" }).click();

  await expect(room.locator(".verdict--red")).toBeVisible();
  await expect(room).toContainText("Not allowed");
  await expect(page.locator(".areas__list")).toContainText("Plant room evacuated");

  // Reopening asks first, then the space is allowed again.
  await page.getByRole("button", { name: "Reopen Plant room evacuated" }).click();
  await page.locator(".areas__confirm").getByRole("button", { name: "Reopen", exact: true }).click();
  await expect(room.locator(".verdict--green")).toBeVisible();
  await context.close();
});

test("stale_feed_greys_map", async ({ browser }) => {
  const { context, page } = await contextAs(browser, "alice");
  await waitLive(page);
  await chooseWork(page, "General maintenance");
  await expect(space(page, "L2-office").locator(".verdict--green")).toBeVisible();

  // Cut the live feed: the stream is refused from now on, and the page is
  // reloaded so its open connection goes (the API itself still answers, so
  // the verdicts are fresh but cannot be called current).
  await page.route("**/api/sites/*/stream*", (route) => route.abort());
  const fresh = page.waitForResponse((r) => r.url().includes("/verdict-map") && r.ok());
  await page.reload();
  await fresh;

  await expect(page.locator(".space-row .verdict--unknown").first()).toBeVisible({ timeout: 25_000 });
  await expect(page.locator(".space-row .verdict--unknown")).toHaveCount(await page.locator(".space-row").count());
  await expect(page.locator(".space-row .verdict--green")).toHaveCount(0);
  await expect(page.locator(".space-row .verdict--red")).toHaveCount(0);
  await expect(space(page, "L2-office")).toContainText("Not current");
  await expect(page.locator(".live-banner")).toBeVisible();

  // The feed comes back: colours return.
  await page.unroute("**/api/sites/*/stream*");
  await expect(space(page, "L2-office").locator(".verdict--green")).toBeVisible({ timeout: 40_000 });
  await context.close();
});

test("override_with_countdown_and_report", async ({ browser }) => {
  const alice = await apiAs("alice");
  await hotWorkPermit(alice, "HOT-2", await spaceShape(alice, "L2-plant-room"));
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
  const dialog = await signInDialog(page, "I override a blocking safety rule for the stated reason");
  await expect(dialog).toContainText("Done. The permit is now active under an emergency override.");
  await dialog.getByRole("button", { name: "Close" }).click();

  const override = page.locator(".permit__override");
  await expect(override).toBeVisible();
  await expect(override).toContainText("life-safety");
  await expect(override).toContainText(/Ends in (29|30) min/);

  // The neighbouring gas-line work is suspended by the system.
  await page.goto(`/sites/${SITE}/permits/GAS-1`);
  await expect(page.locator(".facts")).toContainText("Suspended by the system");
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
    headers: { Accept: "text/event-stream", Authorization: `Bearer ${api.token}` },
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
      const id = lines.find((l) => l.startsWith("id:"))?.slice(3).trim();
      const kind = lines.find((l) => l.startsWith("event:"))?.slice(6).trim();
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
  for (const k of ["site_created", "role_granted", "permit_created", "permit_transitioned", "permit_overridden", "area_closed", "area_reopened", "check_recorded"]) {
    expect(kinds, `the run produced ${k}`).toContain(k);
  }
  const bad = seen.filter(
    (e) => !(EVENT_KINDS as readonly string[]).includes(e.kind) || !isEventOf(e.kind as EventKind, e.data),
  );
  expect(bad.map((e) => `${e.seq} ${e.kind}`)).toEqual([]);
});

test("axe_main_screens", async ({ page }) => {
  async function scan(name: string) {
    const results = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
      .analyze();
    const serious = results.violations
      .filter((v) => v.impact === "serious" || v.impact === "critical")
      .map((v) => `${name}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
    expect(serious).toEqual([]);
  }

  await page.goto("/sign-in");
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await scan("sign-in");

  await signIn(page, "bob");
  await waitLive(page);
  await expect(space(page, "L2-plant-room").locator(".verdict")).toBeVisible();
  await scan("map");

  await page.getByRole("link", { name: "Permits" }).click();
  await expect(page.getByRole("table")).toBeVisible();
  await scan("permits");

  await page.getByRole("link", { name: "HOT-1" }).click();
  await expect(page.getByRole("heading", { name: "History" })).toBeVisible();
  await scan("permit detail");

  await page.getByRole("link", { name: "Check here" }).click();
  await page.getByRole("button", { name: "Level 3 roof access" }).click();
  await page.getByRole("button", { name: "Hot work" }).click();
  await expect(page.locator("section.decision .verdict")).toBeVisible();
  await scan("check here");
});
