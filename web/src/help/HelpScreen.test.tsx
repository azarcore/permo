import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";

import { TOKEN_KEY } from "../api/auth";
import { paths } from "../app/paths";
import { copy } from "../copy";
import { json, mockFetch, on, renderApp, type Route } from "../test/harness";
import { ARTICLES, articleById, articleForScreen } from "./articles";
import type { ScreenId } from "./model";

function routes(roles: string[]): Route[] {
  return [
    on("GET", "/api/whoami", () => json(200, { actor: "ana", account: "acct" })),
    on("GET", "/api/sites", () => json(200, [{ site: "s1", roles_of_caller: roles }])),
    on("GET", "/api/sites/s1", () => json(200, { site: "s1", seq: 3, packs: [], roles_of_caller: roles })),
    on("GET", "/api/sites/s1/permits", () => json(200, [])),
    on("GET", "/api/sites/s1/members", () => json(200, [])),
    on("GET", "/api/sites/s1/model", () => json(200, { site: "s1", name: "B", seq: 3, spaces: [] })),
    on("GET", "/api/sites/s1/catalog", () =>
      json(200, { seq: 3, work_types: [], permit_types: [], controls: [], override: null }),
    ),
  ];
}

beforeEach(() => {
  sessionStorage.setItem(TOKEN_KEY, "tok");
});

async function helpHome(roles: string[]) {
  mockFetch(...routes(roles));
  renderApp(paths.help("s1"));
  await screen.findByRole("heading", { level: 1, name: copy.help.title });
}

const linkNames = () =>
  screen
    .getAllByRole("link")
    .map((l) => l.getAttribute("href"))
    .filter((h): h is string => h?.startsWith("/sites/s1/help/") ?? false);

describe("Help screen", () => {
  it("lists_your_jobs_first", async () => {
    await helpHome(["issuer"]);
    const jobs = await screen.findByRole("heading", { name: copy.help.yourJobs });
    const section = jobs.closest("section") as HTMLElement;
    expect(
      within(section).getByRole("link", { name: new RegExp(articleById("approving-and-issuing")?.title ?? "") }),
    ).toHaveAttribute("href", paths.helpArticle("s1", "approving-and-issuing"));
    expect(within(section).queryByRole("link", { name: new RegExp(articleById("gas-tests")?.title ?? "") })).toBeNull();
    // Your jobs comes before the guide.
    const order = screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent);
    expect(order).toEqual([copy.help.yourJobs, copy.help.guideByJob, copy.help.faqTitle]);
  });

  it("no_matching_roles_lists_everything", async () => {
    for (const roles of [["custom-role"], []]) {
      mockFetch(...routes(roles));
      const view = renderApp(paths.help("s1"));
      await screen.findByRole("heading", { level: 1, name: copy.help.title });
      await screen.findByRole("heading", { name: copy.help.guideByJob });
      expect(screen.queryByRole("heading", { name: copy.help.yourJobs })).toBeNull();
      const hrefs = linkNames();
      for (const a of ARTICLES) expect(hrefs, a.id).toContain(paths.helpArticle("s1", a.id));
      expect(hrefs).toContain(paths.helpArticle("s1", "no-role-at-this-site"));
      view.unmount();
    }
  });

  it("search_finds_the_unsafe_floor_article_first", async () => {
    const user = userEvent.setup();
    await helpHome([]);
    await user.type(screen.getByRole("searchbox", { name: copy.help.searchLabel }), "unsafe floor");
    const results = screen.getByRole("list", { name: copy.help.resultsLabel });
    const first = within(results).getAllByRole("link")[0];
    expect(first).toHaveAttribute("href", paths.helpArticle("s1", "unsafe-floor"));
    expect(screen.queryByRole("heading", { name: copy.help.faqTitle })).toBeNull();
  });

  it("search_with_no_match_says_so", async () => {
    const user = userEvent.setup();
    await helpHome([]);
    await user.type(screen.getByRole("searchbox"), "zzzzqqq");
    expect(screen.getByRole("status")).toHaveTextContent(copy.help.noResults);
  });

  it("opens_one_article_with_related_links", async () => {
    mockFetch(...routes(["issuer"]));
    renderApp(paths.helpArticle("s1", "using-help"));
    const title = articleById("using-help")?.title ?? "";
    expect(await screen.findByRole("heading", { level: 1, name: title })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: copy.help.backToHelp })).toHaveAttribute("href", paths.help("s1"));
    expect(screen.getByRole("link", { name: articleById("getting-around")?.title ?? "" })).toHaveAttribute(
      "href",
      paths.helpArticle("s1", "getting-around"),
    );
  });

  it("unknown_article_shows_the_help_home_with_a_line", async () => {
    mockFetch(...routes([]));
    renderApp(paths.helpArticle("s1", "nope"));
    expect(await screen.findByText(copy.help.notFound)).toBeInTheDocument();
    expect(screen.getByRole("searchbox", { name: copy.help.searchLabel })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: copy.help.guideByJob })).toBeInTheDocument();
  });

  it("help_item_is_in_the_sidebar_for_a_person_with_no_role", async () => {
    mockFetch(...routes([]));
    renderApp("/sites/s1/me");
    const nav = await screen.findByRole("navigation", { name: copy.shell.nav });
    expect(within(nav).getByRole("link", { name: copy.shell.help })).toHaveAttribute("href", paths.help("s1"));
  });

  it("breadcrumb_names_the_article_by_its_title", async () => {
    mockFetch(...routes([]));
    renderApp(paths.helpArticle("s1", "gas-tests"));
    const crumbs = await screen.findByRole("navigation", { name: copy.shell.breadcrumb });
    expect(within(crumbs).getByText(articleById("gas-tests")?.title ?? "")).toHaveAttribute("aria-current", "page");
    expect(crumbs.textContent).not.toContain("gas-tests");
  });
});

describe("per-screen help links", () => {
  // The route table: each screen's path and the screen id its header names.
  const SCREEN_ROUTES: [ScreenId, string][] = [
    ["map", "/sites/s1/map"],
    ["permits", "/sites/s1/permits"],
    ["permit", "/sites/s1/permits/P-1"],
    ["check", "/sites/s1/check"],
    ["overrides", "/sites/s1/overrides"],
    ["me", "/sites/s1/me"],
    ["areas", "/sites/s1/areas"],
    ["isolations", "/sites/s1/isolations"],
    ["gas", "/sites/s1/gas"],
    ["people", "/sites/s1/people"],
    ["help", "/sites/s1/help"],
  ];

  it.each(SCREEN_ROUTES)("%s_header_links_to_its_article", async (screenId, path) => {
    mockFetch(...routes(["requester", "site-admin"]));
    renderApp(path);
    const article = articleForScreen(screenId);
    expect(article, screenId).toBeDefined();
    // The sidebar has a "Help" item too; the header's link goes to the article.
    const want = paths.helpArticle("s1", article?.id ?? "");
    await waitFor(() =>
      expect(screen.getAllByRole("link", { name: copy.help.link }).map((l) => l.getAttribute("href"))).toContain(want),
    );
    expect(article?.screens).toContain(screenId);
  });

  it("the_site_picker_has_no_help_link", async () => {
    mockFetch(
      on("GET", "/api/whoami", () => json(200, { actor: "ana", account: "acct" })),
      on("GET", "/api/sites", () =>
        json(200, [
          { site: "s1", roles_of_caller: [] },
          { site: "s2", roles_of_caller: [] },
        ]),
      ),
    );
    renderApp("/");
    await screen.findByRole("heading", { level: 1 });
    await waitFor(() => expect(screen.queryByText(/loading/i)).toBeNull());
    expect(screen.queryAllByRole("link", { name: copy.help.link })).toHaveLength(0);
  });
});

describe("using-help article", () => {
  it("has_no_header_help_link_to_itself", async () => {
    mockFetch(...routes([]));
    renderApp(paths.helpArticle("s1", "using-help"));
    await screen.findByRole("heading", { level: 1, name: articleById("using-help")?.title ?? "" });
    const hrefs = screen.getAllByRole("link", { name: copy.help.link }).map((l) => l.getAttribute("href"));
    expect(hrefs).not.toContain(paths.helpArticle("s1", "using-help"));
  });
});
