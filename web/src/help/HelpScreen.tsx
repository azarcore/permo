// The Help screen, at /sites/:site/help (the search box, "Your jobs", the
// guide by job and the FAQ) and /sites/:site/help/:article (one article with
// its related links). Site-scoped because names come from the site's packs.
// Needs no role. Ink only: help never uses a verdict colour.

import { Link, useParams } from "react-router";
import { useState, type ReactNode } from "react";

import { Input } from "@/components/ui/input";

import { PageHeader } from "../app/PageHeader";
import { paths } from "../app/paths";
import { copy } from "../copy";
import { ArticleBody } from "./ArticleBody";
import { ARTICLES, articleById, articleForScreen } from "./articles";
import { useHelpContext } from "./context";
import type { Article } from "./model";
import { searchArticles } from "./search";

const LINK =
  "rounded-md outline-none focus-visible:ring-[3px] focus-visible:ring-ring";

function ArticleLinks({ site, articles, label }: { site: string; articles: readonly Article[]; label: string }) {
  return (
    <ul className="grid gap-1 divide-y divide-hairline" aria-label={label}>
      {articles.map((a) => (
        <li key={a.id}>
          <Link to={paths.helpArticle(site, a.id)} className={`${LINK} grid min-h-11 gap-0.5 py-2`}>
            <span className="text-sm font-semibold text-primary underline-offset-4 [overflow-wrap:anywhere] hover:underline">
              {a.title}
            </span>
            <span className="text-sm text-muted-foreground">{a.summary}</span>
          </Link>
        </li>
      ))}
    </ul>
  );
}

function ArticleList({ site, articles, label }: { site: string; articles: readonly Article[]; label: string }) {
  return (
    <section className="grid gap-2">
      <h2 className="text-base font-extrabold tracking-[-0.01em]">{label}</h2>
      <ArticleLinks site={site} articles={articles} label={label} />
    </section>
  );
}

function HelpHome({ site, notFound }: { site: string; notFound: boolean }) {
  const ctx = useHelpContext(site);
  const [query, setQuery] = useState("");
  const searching = query.trim() !== "";
  const found = searching ? searchArticles(query, ARTICLES, ctx) : [];
  const guide = ARTICLES.filter((a) => a.kind === "guide");
  const faq = ARTICLES.filter((a) => a.kind === "faq");
  // Held roles that match no article (other pack, or no role) hide "Your jobs"; everything stays listed.
  const mine = guide.filter((a) => a.audience !== "everyone" && a.audience.some((r) => ctx.heldRoles.has(r)));

  let body: ReactNode;
  if (searching) {
    body =
      found.length === 0 ? (
        <p role="status" className="text-sm text-muted-foreground">
          {copy.help.noResults}
        </p>
      ) : (
        <>
          <p role="status" className="text-sm text-muted-foreground">
            {copy.help.results(found.length)}
          </p>
          <ArticleLinks site={site} articles={found} label={copy.help.resultsLabel} />
        </>
      );
  } else {
    body = (
      <>
        {mine.length > 0 && <ArticleList site={site} articles={mine} label={copy.help.yourJobs} />}
        <ArticleList site={site} articles={guide} label={copy.help.guideByJob} />
        <ArticleList site={site} articles={faq} label={copy.help.faqTitle} />
      </>
    );
  }

  return (
    <section className="grid max-w-3xl gap-6" aria-labelledby="help-title">
      <PageHeader help="help" titleId="help-title" title={copy.help.title} subtitle={copy.help.intro} />
      {notFound && (
        <p role="status" className="border-l-4 border-foreground pl-3 text-sm font-semibold">
          {copy.help.notFound}
        </p>
      )}
      <Input
        type="search"
        aria-label={copy.help.searchLabel}
        placeholder={copy.help.searchPlaceholder}
        value={query}
        autoComplete="off"
        onChange={(e) => setQuery(e.target.value)}
      />
      {body}
    </section>
  );
}

function HelpArticle({ site, article }: { site: string; article: Article }) {
  const ctx = useHelpContext(site);
  // The Help screen's own guide article does not link to itself.
  const ownGuide = articleForScreen("help")?.id === article.id;
  return (
    <article className="grid max-w-3xl gap-5" aria-labelledby="help-article-title">
      <Link to={paths.help(site)} className={`${LINK} min-h-11 w-fit py-2 text-sm font-semibold text-primary underline-offset-4 hover:underline`}>
        {copy.help.backToHelp}
      </Link>
      <PageHeader help={ownGuide ? undefined : "help"} titleId="help-article-title" title={article.title} subtitle={article.summary} />
      <ArticleBody article={article} ctx={ctx} articleHref={(id) => paths.helpArticle(site, id)} />
    </article>
  );
}

export function HelpScreen() {
  const { site = "", article } = useParams();
  if (article === undefined) return <HelpHome site={site} notFound={false} />;
  const found = articleById(article);
  if (found === undefined) return <HelpHome site={site} notFound />;
  return <HelpArticle key={found.id} site={site} article={found} />;
}
