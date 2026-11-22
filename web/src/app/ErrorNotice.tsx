// A failed request in plain words, with a retry button.

import { copy } from "../copy";

export function ErrorNotice({ message, onRetry }: { message: string; onRetry: () => void }) {
  return (
    <div className="notice notice--error" role="alert">
      <span className="notice__icon" aria-hidden="true">
        !
      </span>
      <div>
        <p>{message}</p>
        <button type="button" className="button" onClick={onRetry}>
          {copy.errors.retry}
        </button>
      </div>
    </div>
  );
}
