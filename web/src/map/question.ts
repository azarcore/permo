// The map's question, remembered per site for this browser session: the
// map restores it, and the Overview's mini-map asks about its work type.

/** The map's question: what the URL query holds (absent: the default). */
export interface Question {
  work: string | null;
  at: string | null;
  until: string | null;
}

export const questionKey = (site: string) => `permo.mapQuestion.${site}`;

/** The question last asked on this site in this browser session, if any. */
export function readQuestion(site: string): Question | null {
  try {
    const raw = window.sessionStorage.getItem(questionKey(site));
    if (raw === null) return null;
    const v = JSON.parse(raw) as Partial<Question> | null;
    const str = (x: unknown) => (typeof x === "string" && x !== "" ? x : null);
    const q = { work: str(v?.work), at: str(v?.at), until: str(v?.until) };
    return q.work === null && q.at === null && q.until === null ? null : q;
  } catch {
    return null;
  }
}

export function writeQuestion(site: string, q: Question) {
  try {
    window.sessionStorage.setItem(questionKey(site), JSON.stringify(q));
  } catch {
    // Not remembered; the question still applies to this visit.
  }
}
